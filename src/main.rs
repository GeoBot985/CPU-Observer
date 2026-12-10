#[cfg(windows)]
use cpuobserver::{capture, performance, resolver};

use std::{
    collections::{BTreeMap, HashMap},
    env,
    sync::mpsc,
    time::{Duration, Instant},
};

#[derive(Default)]
struct ModeResolutionCounters {
    samples: u64,
    decoded: u64,
    live_memory: u64,
    image_based: u64,
    unresolved: u64,
}

impl ModeResolutionCounters {
    fn as_json(&self) -> serde_json::Value {
        serde_json::json!({
            "samples": self.samples,
            "decoded_samples": self.decoded,
            "live_memory_samples": self.live_memory,
            "image_based_samples": self.image_based,
            "unresolved_samples": self.unresolved,
            "resolution_coverage_percent": if self.samples == 0 { 0.0 } else { self.decoded as f64 * 100.0 / self.samples as f64 }
        })
    }
}

fn main() {
    if let Err(error) = run() {
        eprintln!("cpuobserver: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.iter().any(|arg| arg == "--version" || arg == "-V") {
        println!(
            "CPU Observer v{} build={} built_unix={}",
            env!("CARGO_PKG_VERSION"),
            env!("ETW_PROBE_BUILD_ID"),
            env!("ETW_PROBE_BUILD_TIME")
        );
        return Ok(());
    }
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        println!(
            "CPU Observer v1.0.0 ({})\n\nUsage: cpuobserver [--speed MODE] [--no-color] [--history COUNT] [--headless --duration SECONDS --stats-json] [--diagnostics] [--version]\n\nSpeed modes: educational, very-slow, slow, normal, fast, very-fast, maximum. Default: live terminal observer using genuine Windows ETW samples.",
            env!("ETW_PROBE_BUILD_ID")
        );
        return Ok(());
    }
    if args.iter().any(|arg| arg == "--diagnostics") {
        #[cfg(windows)]
        {
            println!(
                "{}",
                serde_json::to_string_pretty(
                    &serde_json::json!({"machine":capture::diagnostics(),"token":capture::token_report()})
                )?
            );
        }
        #[cfg(not(windows))]
        return Err("CPU Observer requires 64-bit Windows".into());
        return Ok(());
    }
    let duration = arg_value(&args, "--duration")
        .map(|s| s.parse::<u64>())
        .transpose()?
        .unwrap_or(10);
    if !args.iter().any(|arg| arg == "--headless") {
        #[cfg(windows)]
        return cpuobserver::ui::run(&args);
        #[cfg(not(windows))]
        return Err("CPU Observer requires 64-bit Windows".into());
    }
    #[cfg(windows)]
    {
        let evidence_file = evidence_file_path();
        match headless_capture(Duration::from_secs(duration)) {
            Ok(report) => {
                let json = serde_json::to_string_pretty(&report)?;
                if args.iter().any(|arg| arg == "--stats-json") {
                    std::fs::create_dir_all(
                        evidence_file.parent().unwrap_or(std::path::Path::new(".")),
                    )?;
                    std::fs::write(&evidence_file, &json)?;
                }
                println!("{json}");
            }
            Err(error) => {
                let failure = serde_json::json!({"build_id":env!("ETW_PROBE_BUILD_ID"), "executable":env::current_exe().ok(), "status":"failed_to_start", "error":error, "diagnostics":capture::diagnostics()});
                let json = serde_json::to_string_pretty(&failure)?;
                if args.iter().any(|arg| arg == "--stats-json") {
                    std::fs::create_dir_all(
                        evidence_file.parent().unwrap_or(std::path::Path::new(".")),
                    )?;
                    std::fs::write(&evidence_file, &json)?;
                }
                println!("{json}");
                return Err("native ETW capture did not start; see JSON evidence".into());
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = Duration::from_secs(duration);
        return Err("CPU Observer requires 64-bit Windows".into());
    }
    Ok(())
}

#[cfg(windows)]
fn headless_capture(duration: Duration) -> Result<serde_json::Value, String> {
    const QUEUE_CAPACITY: usize = 262_144;
    const HEADLESS_RETENTION_CAPACITY: usize = 1_500_000;
    const RESOLUTION_CACHE_CAPACITY: usize = 32_768;
    let run_started = Instant::now();
    let resources_before = process_resource_snapshot();
    let (sender, receiver) = mpsc::sync_channel(QUEUE_CAPACITY);
    let drain = std::thread::Builder::new()
        .name("cpuobserver-headless-sample-drain".into())
        .spawn(move || {
            let mut samples = Vec::new();
            let mut retention_drops = 0u64;
            for sample in receiver {
                if samples.len() < HEADLESS_RETENTION_CAPACITY {
                    samples.push(sample);
                } else {
                    retention_drops += 1;
                }
            }
            (samples, retention_drops)
        })
        .map_err(|error| format!("could not start headless sample drain: {error}"))?;
    let capture_result = capture::run_with_samples(duration, Some(sender));
    let (mut samples, headless_retention_drops) = drain
        .join()
        .map_err(|_| "headless sample drain thread panicked".to_string())?;
    let stats = capture_result?;
    let mut lifecycle_identity_recovered_after_capture = 0u64;
    for sample in &mut samples {
        let was_unknown = sample.process_id == 0;
        capture::refresh_sample_identity(sample);
        if was_unknown && sample.process_id != 0 {
            lifecycle_identity_recovered_after_capture += 1;
        }
    }
    let processing_started = Instant::now();
    let captured_images = capture::loaded_images_snapshot();
    let captured_image_mappings = captured_images.len();
    let captured_kernel_image_mappings = captured_images
        .iter()
        .filter(|image| image.process_id == 0)
        .count();
    let mut captured_images_by_pid = BTreeMap::<u32, u64>::new();
    let mut captured_modules = HashMap::<u32, Vec<resolver::ModuleRange>>::new();
    for image in captured_images {
        *captured_images_by_pid.entry(image.process_id).or_default() += 1;
        captured_modules
            .entry(image.process_id)
            .or_default()
            .push(resolver::ModuleRange {
                base: image.base,
                size: image.size,
                process_generation: image.process_generation,
                name: image.name,
                image_path: resolver::normalize_kernel_image_path(&image.image_path),
                timestamp: Some(image.timestamp),
                checksum: Some(image.checksum),
                loaded_at_raw: Some(image.loaded_at_raw),
                unloaded_at_raw: image.unloaded_at_raw,
            });
    }
    let mut process_names = HashMap::<(u32, u64), String>::new();
    let mut samples_by_process = BTreeMap::<String, u64>::new();
    let mut samples_by_pid = BTreeMap::<u32, u64>::new();
    let mut samples_by_module = BTreeMap::<String, u64>::new();
    let mut decoded_samples_by_process = BTreeMap::<String, u64>::new();
    let mut decoded_samples_by_pid = BTreeMap::<u32, u64>::new();
    let mut decoded_samples_by_module = BTreeMap::<String, u64>::new();
    let mut image_based_samples_by_process = BTreeMap::<String, u64>::new();
    let mut image_based_samples_by_pid = BTreeMap::<u32, u64>::new();
    let mut image_based_samples_by_module = BTreeMap::<String, u64>::new();
    let mut decoded_cache = HashMap::<
        (
            u32,
            Option<u64>,
            u64,
            Option<u64>,
            Option<i64>,
            Option<u32>,
            Option<u32>,
        ),
        Result<(cpuobserver::decode::Decoded, &'static str), resolver::ResolutionFailure>,
    >::new();
    let mut decoded_samples = 0u64;
    let mut unresolved_samples = 0u64;
    let mut explanation_covered_samples = 0u64;
    let mut module_attributed_samples = 0u64;
    let mut live_memory_samples = 0u64;
    let mut image_based_samples = 0u64;
    let mut user_resolution = ModeResolutionCounters::default();
    let mut kernel_resolution = ModeResolutionCounters::default();
    let mut unresolved_by_reason = BTreeMap::<String, u64>::new();
    for sample in &samples {
        let is_kernel = sample.instruction_pointer & (1u64 << 63) != 0;
        let mode_resolution = if is_kernel {
            &mut kernel_resolution
        } else {
            &mut user_resolution
        };
        mode_resolution.samples += 1;
        let module_pid = if is_kernel { 0 } else { sample.process_id };
        let captured_module = captured_modules.get(&module_pid).and_then(|images| {
            images.iter().rev().find(|module| {
                (is_kernel || sample.process_generation.is_some())
                    && resolver::module_valid_for_sample(sample, module)
            })
        });
        let fallback_unmatched = if captured_module.is_none() {
            captured_modules.get(&module_pid).and_then(|images| {
                images.iter().rev().find(|module| {
                    module.base <= sample.instruction_pointer
                        && sample.instruction_pointer
                            < module.base.saturating_add(u64::from(module.size))
                        && module
                            .loaded_at_raw
                            .is_some_and(|loaded| sample.timestamp_raw >= loaded)
                        && module
                            .unloaded_at_raw
                            .is_none_or(|unloaded| sample.timestamp_raw < unloaded)
                })
            })
        } else {
            None
        };
        let selected_module = captured_module.or(fallback_unmatched).cloned();
        let module_list = selected_module.as_slice();
        let process_name = if sample.process_id != 0 {
            *samples_by_pid.entry(sample.process_id).or_default() += 1;
            let generation = sample.process_generation.unwrap_or_default();
            let process_name = process_names
                .entry((sample.process_id, generation))
                .or_insert_with(|| {
                    if sample.process_generation.is_some_and(|generation| {
                        capture::is_active_process_generation(sample.process_id, generation)
                    }) && sample.thread_generation.is_some_and(|generation| {
                        capture::is_active_thread_lifetime(
                            sample.thread_id,
                            sample.process_id,
                            generation,
                        )
                    }) {
                        resolver::process_name(sample.process_id)
                    } else {
                        "Unknown".into()
                    }
                });
            cpuobserver::increment_label_count(&mut samples_by_process, process_name);
            Some(process_name.clone())
        } else {
            None
        };
        let module_name = selected_module.as_ref().map(|module| module.name.clone());
        if let Some(module_name) = &module_name {
            module_attributed_samples += 1;
            cpuobserver::increment_label_count(&mut samples_by_module, module_name);
        }
        let key = (
            sample.process_id,
            sample.process_generation,
            sample.instruction_pointer,
            selected_module.as_ref().map(|module| module.base),
            selected_module
                .as_ref()
                .and_then(|module| module.loaded_at_raw),
            selected_module.as_ref().and_then(|module| module.timestamp),
            selected_module.as_ref().and_then(|module| module.checksum),
        );
        if !decoded_cache.contains_key(&key) {
            if decoded_cache.len() >= RESOLUTION_CACHE_CAPACITY {
                decoded_cache.clear();
            }
            let decoded =
                resolver::resolve_instruction_bytes(sample, module_list).and_then(|code| {
                    cpuobserver::decode::decode_bitness(
                        code.bitness,
                        sample.instruction_pointer,
                        &code.bytes,
                    )
                    .map(|decoded| (decoded, code.source))
                    .ok_or(resolver::ResolutionFailure::DecoderRejected)
                });
            decoded_cache.insert(key, decoded);
        }
        if let Some(Ok((decoded, source))) = decoded_cache.get(&key) {
            decoded_samples += 1;
            if sample.process_id != 0 {
                *decoded_samples_by_pid.entry(sample.process_id).or_default() += 1;
            }
            mode_resolution.decoded += 1;
            if *source == "Matching PE image on disk" {
                if sample.process_id != 0 {
                    *image_based_samples_by_pid
                        .entry(sample.process_id)
                        .or_default() += 1;
                }
                if let Some(process_name) = process_name.as_deref() {
                    cpuobserver::increment_label_count(
                        &mut image_based_samples_by_process,
                        process_name,
                    );
                }
                if let Some(module_name) = module_name.as_deref() {
                    cpuobserver::increment_label_count(
                        &mut image_based_samples_by_module,
                        module_name,
                    );
                }
            }
            if let Some(process_name) = process_name {
                cpuobserver::increment_label_count(&mut decoded_samples_by_process, &process_name);
            }
            if let Some(module_name) = module_name {
                cpuobserver::increment_label_count(&mut decoded_samples_by_module, &module_name);
            }
            match *source {
                "Live process memory" => {
                    live_memory_samples += 1;
                    mode_resolution.live_memory += 1;
                }
                "Matching PE image on disk" => {
                    image_based_samples += 1;
                    mode_resolution.image_based += 1;
                }
                _ => {}
            }
            if decoded.explanation_covered {
                explanation_covered_samples += 1;
            }
        } else {
            unresolved_samples += 1;
            mode_resolution.unresolved += 1;
            let reason = decoded_cache
                .get(&key)
                .and_then(|result| result.as_ref().err())
                .copied()
                .unwrap_or(resolver::ResolutionFailure::ModuleNotMapped)
                .as_str()
                .to_string();
            *unresolved_by_reason.entry(reason).or_default() += 1;
        }
    }
    let resolution_cache_resolved_entries =
        decoded_cache.values().filter(|item| item.is_ok()).count() as u64;
    let resolution_cache_unresolved_entries =
        decoded_cache.values().filter(|item| item.is_err()).count() as u64;
    let captured_identity_examples_by_pid = captured_modules
        .iter()
        .filter(|(pid, _)| samples_by_pid.get(pid).copied().unwrap_or(0) >= 1_000)
        .map(|(pid, images)| {
            (
                *pid,
                images
                    .iter()
                    .filter(|image| image.name.eq_ignore_ascii_case("cpuobserver_workload.exe"))
                    .map(|image| {
                        serde_json::json!({
                            "name": image.name,
                            "image_path": image.image_path,
                            "base": format!("0x{:016X}", image.base),
                            "size": image.size,
                            "timestamp": image.timestamp,
                            "checksum": image.checksum,
                            "loaded_at_raw": image.loaded_at_raw,
                            "unloaded_at_raw": image.unloaded_at_raw
                        })
                    })
                    .collect::<Vec<_>>(),
            )
        })
        .collect::<BTreeMap<_, _>>();
    let explanation_coverage_percent = if decoded_samples == 0 {
        0.0
    } else {
        100.0 * explanation_covered_samples as f64 / decoded_samples as f64
    };
    let processing_seconds = processing_started.elapsed().as_secs_f64();
    let wall_seconds = run_started.elapsed().as_secs_f64();
    let resources_after = process_resource_snapshot();
    let resource_metrics = match (resources_before, resources_after) {
        (Some(before), Some(after)) => {
            let cpu_seconds =
                after.cpu_time_100ns.saturating_sub(before.cpu_time_100ns) as f64 / 10_000_000.0;
            let logical_processors = std::thread::available_parallelism()
                .map(usize::from)
                .unwrap_or(1);
            serde_json::json!({
                "measurement_scope": "cpuobserver process, from before capture through headless decoding",
                "wall_seconds": wall_seconds,
                "process_cpu_seconds": cpu_seconds,
                "process_cpu_percent_of_total_machine_capacity": performance::total_capacity_percent(cpu_seconds, wall_seconds, logical_processors),
                "logical_processors": logical_processors,
                "working_set_bytes_at_end": after.working_set_bytes,
                "peak_working_set_bytes": after.peak_working_set_bytes,
                "private_bytes_at_end": after.private_bytes
            })
        }
        _ => serde_json::json!({"status":"unavailable"}),
    };
    let mut report = serde_json::to_value(&stats).map_err(|error| error.to_string())?;
    report["pipeline"] = serde_json::json!({
        "samples_queued": samples.len(),
        "retained_samples_with_unknown_lifecycle_identity": samples.iter().filter(|sample| sample.process_id == 0).count(),
        "retained_sample_identities_recovered_after_capture": lifecycle_identity_recovered_after_capture,
        "bounded_queue_capacity": QUEUE_CAPACITY,
        "headless_retention_capacity": HEADLESS_RETENTION_CAPACITY,
        "headless_retention_drops": headless_retention_drops,
        "code_source": "read-only live process memory, then identity-matched PE image reconstruction",
        "decoded_samples": decoded_samples,
        "live_memory_samples": live_memory_samples,
        "image_based_samples": image_based_samples,
        "resolution_by_execution_mode": {
            "classification": "instruction-address high-bit heuristic",
            "user": user_resolution.as_json(),
            "kernel": kernel_resolution.as_json()
        },
        "unresolved_samples": unresolved_samples,
        "unresolved_samples_by_failure_reason": unresolved_by_reason,
        "resolution_cache_resolved_entries": resolution_cache_resolved_entries,
        "resolution_cache_unresolved_entries": resolution_cache_unresolved_entries,
        "module_attributed_samples": module_attributed_samples,
        "samples_by_process": samples_by_process,
        "samples_by_pid": samples_by_pid,
        "samples_by_module": samples_by_module,
        "decoded_samples_by_process": decoded_samples_by_process,
        "decoded_samples_by_pid": decoded_samples_by_pid,
        "decoded_samples_by_module": decoded_samples_by_module,
        "image_based_samples_by_process": image_based_samples_by_process,
        "image_based_samples_by_pid": image_based_samples_by_pid,
        "image_based_samples_by_module": image_based_samples_by_module,
        "kernel_image_reconstruction_samples": kernel_resolution.image_based,
        "kernel_modules_discovered": captured_kernel_image_mappings,
        "captured_image_mappings": captured_image_mappings,
        "captured_images_by_pid": captured_images_by_pid,
        "captured_image_identity_examples_by_pid": captured_identity_examples_by_pid,
        "captured_kernel_image_mappings": captured_kernel_image_mappings,
        "capture_image_mapping_events_dropped": stats.image_mapping_events_dropped,
        "explanation_covered_samples": explanation_covered_samples,
        "explanation_coverage_percent": explanation_coverage_percent,
        "processing_seconds": processing_seconds
    });
    report["process_resources"] = resource_metrics;
    Ok(report)
}

#[cfg(windows)]
struct ProcessResourceSnapshot {
    cpu_time_100ns: u64,
    working_set_bytes: Option<usize>,
    peak_working_set_bytes: Option<usize>,
    private_bytes: Option<usize>,
}

#[cfg(windows)]
fn process_resource_snapshot() -> Option<ProcessResourceSnapshot> {
    use windows_sys::Win32::{
        Foundation::FILETIME,
        System::{
            ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX},
            Threading::{GetCurrentProcess, GetProcessTimes},
        },
    };
    let process = unsafe { GetCurrentProcess() };
    let mut creation = FILETIME::default();
    let mut exit = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    if unsafe { GetProcessTimes(process, &mut creation, &mut exit, &mut kernel, &mut user) } == 0 {
        return None;
    }
    let filetime =
        |value: FILETIME| ((value.dwHighDateTime as u64) << 32) | value.dwLowDateTime as u64;
    let mut memory = PROCESS_MEMORY_COUNTERS_EX {
        cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        ..Default::default()
    };
    let memory_ok = unsafe {
        GetProcessMemoryInfo(
            process,
            (&mut memory as *mut PROCESS_MEMORY_COUNTERS_EX).cast(),
            std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        )
    } != 0;
    Some(ProcessResourceSnapshot {
        cpu_time_100ns: filetime(kernel).saturating_add(filetime(user)),
        working_set_bytes: memory_ok.then_some(memory.WorkingSetSize),
        peak_working_set_bytes: memory_ok.then_some(memory.PeakWorkingSetSize),
        private_bytes: memory_ok.then_some(memory.PrivateUsage),
    })
}

fn arg_value<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter()
        .position(|arg| arg == name)
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
}

fn evidence_file_path() -> std::path::PathBuf {
    if let Ok(executable) = env::current_exe() {
        let mut cursor = executable.parent().map(std::path::Path::to_path_buf);
        for _ in 0..8 {
            let Some(directory) = cursor else { break };
            if directory.file_name().is_some_and(|name| name == "target")
                && let Some(root) = directory.parent()
            {
                return root.join("evidence").join("cpu01-last-run.json");
            }
            cursor = directory.parent().map(std::path::Path::to_path_buf);
        }
    }
    env::current_dir()
        .unwrap_or_else(|_| std::path::PathBuf::from("."))
        .join("evidence")
        .join("cpu01-last-run.json")
}
