#[cfg(windows)]
use cpuobserver::{capture, performance, resolver};

use std::{
    collections::{BTreeMap, HashMap},
    env,
    sync::mpsc,
    time::{Duration, Instant},
};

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
            "CPU Observer v0.1 ({})\n\nUsage: cpuobserver [--speed MODE] [--no-color] [--history COUNT] [--headless --duration SECONDS --stats-json] [--diagnostics] [--version]\n\nSpeed modes: educational, very-slow, slow, normal, fast, very-fast, maximum. Default: live terminal observer using genuine Windows ETW samples.",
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
    let (samples, headless_retention_drops) = drain
        .join()
        .map_err(|_| "headless sample drain thread panicked".to_string())?;
    let stats = capture_result?;
    let processing_started = Instant::now();
    let mut modules = HashMap::<u32, Vec<resolver::ModuleRange>>::new();
    let mut kernel_modules = None::<Vec<resolver::ModuleRange>>;
    let mut process_names = HashMap::<u32, String>::new();
    let mut samples_by_process = BTreeMap::<String, u64>::new();
    let mut samples_by_module = BTreeMap::<String, u64>::new();
    let mut decoded_samples_by_process = BTreeMap::<String, u64>::new();
    let mut decoded_samples_by_module = BTreeMap::<String, u64>::new();
    let mut decoded_cache =
        HashMap::<(u32, u64), Option<(cpuobserver::decode::Decoded, &'static str)>>::new();
    let mut decoded_samples = 0u64;
    let mut unresolved_samples = 0u64;
    let mut explanation_covered_samples = 0u64;
    let mut module_attributed_samples = 0u64;
    let mut live_memory_samples = 0u64;
    let mut image_based_samples = 0u64;
    for sample in &samples {
        let is_kernel = sample.instruction_pointer & (1u64 << 63) != 0;
        let module_list = if is_kernel {
            kernel_modules
                .get_or_insert_with(resolver::kernel_modules)
                .as_slice()
        } else {
            modules
                .entry(sample.process_id)
                .or_insert_with(|| resolver::process_modules(sample.process_id))
                .as_slice()
        };
        let process_name = if sample.process_id != 0 {
            let process_name = process_names
                .entry(sample.process_id)
                .or_insert_with(|| resolver::process_name(sample.process_id));
            cpuobserver::increment_label_count(&mut samples_by_process, process_name);
            Some(process_name.clone())
        } else {
            None
        };
        let module_name = module_list
            .iter()
            .find(|module| {
                module.size > 0
                    && sample.instruction_pointer >= module.base
                    && sample.instruction_pointer < module.base.saturating_add(module.size as u64)
            })
            .map(|module| module.name.clone());
        if let Some(module_name) = &module_name {
            module_attributed_samples += 1;
            cpuobserver::increment_label_count(&mut samples_by_module, module_name);
        }
        let key = (sample.process_id, sample.instruction_pointer);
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
                });
            decoded_cache.insert(key, decoded);
        }
        if let Some(Some((decoded, source))) = decoded_cache.get(&key) {
            decoded_samples += 1;
            if let Some(process_name) = process_name {
                cpuobserver::increment_label_count(&mut decoded_samples_by_process, &process_name);
            }
            if let Some(module_name) = module_name {
                cpuobserver::increment_label_count(&mut decoded_samples_by_module, &module_name);
            }
            match *source {
                "Live process memory" => live_memory_samples += 1,
                "Matching PE image on disk" => image_based_samples += 1,
                _ => {}
            }
            if decoded.explanation_covered {
                explanation_covered_samples += 1;
            }
        } else {
            unresolved_samples += 1;
        }
    }
    let resolution_cache_resolved_entries =
        decoded_cache.values().filter(|item| item.is_some()).count() as u64;
    let resolution_cache_unresolved_entries =
        decoded_cache.values().filter(|item| item.is_none()).count() as u64;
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
    let mut report = serde_json::to_value(stats).map_err(|error| error.to_string())?;
    report["pipeline"] = serde_json::json!({
        "samples_queued": samples.len(),
        "bounded_queue_capacity": QUEUE_CAPACITY,
        "headless_retention_capacity": HEADLESS_RETENTION_CAPACITY,
        "headless_retention_drops": headless_retention_drops,
        "code_source": "read-only live process memory, then identity-matched PE image reconstruction",
        "decoded_samples": decoded_samples,
        "live_memory_samples": live_memory_samples,
        "image_based_samples": image_based_samples,
        "unresolved_samples": unresolved_samples,
        "resolution_cache_resolved_entries": resolution_cache_resolved_entries,
        "resolution_cache_unresolved_entries": resolution_cache_unresolved_entries,
        "module_attributed_samples": module_attributed_samples,
        "samples_by_process": samples_by_process,
        "samples_by_module": samples_by_module,
        "decoded_samples_by_process": decoded_samples_by_process,
        "decoded_samples_by_module": decoded_samples_by_module,
        "kernel_image_reconstruction_samples": 0,
        "kernel_modules_discovered": kernel_modules.as_ref().map_or(0, Vec::len),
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
