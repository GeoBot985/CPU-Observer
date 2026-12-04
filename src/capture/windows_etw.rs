use serde::Serialize;
use std::{
    ffi::OsStr,
    mem::size_of,
    os::windows::ffi::OsStrExt,
    ptr,
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    thread,
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::System::Diagnostics::Etw::{
        CONTROLTRACE_HANDLE, ControlTraceW, EVENT_RECORD, EVENT_TRACE_CONTROL_STOP,
        EVENT_TRACE_FLAG_IMAGE_LOAD, EVENT_TRACE_FLAG_PROCESS, EVENT_TRACE_FLAG_PROFILE,
        EVENT_TRACE_FLAG_THREAD, EVENT_TRACE_LOGFILEW, EVENT_TRACE_PROPERTIES,
        EVENT_TRACE_REAL_TIME_MODE, EVENT_TRACE_SYSTEM_LOGGER_MODE, OpenTraceW,
        PROCESS_TRACE_MODE_EVENT_RECORD, PROCESS_TRACE_MODE_REAL_TIME, PROCESSTRACE_HANDLE,
        ProcessTrace, StartTraceW, SystemTraceControlGuid, TRACE_LOGFILE_HEADER,
        TRACE_PROFILE_INTERVAL, TraceSampledProfileIntervalInfo, TraceSetInformation,
        WNODE_FLAG_TRACED_GUID,
    },
    core::GUID,
};

const SESSION: &str = "NT Kernel Logger";
const ERROR_ACCESS_DENIED: u32 = 5;
const ERROR_PRIVILEGE_NOT_HELD: u32 = 1314;
const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
const ERROR_ALREADY_EXISTS: u32 = 183;

static RUNNING: AtomicBool = AtomicBool::new(true);
static SAMPLES: AtomicU64 = AtomicU64::new(0);
static LAST_IP: AtomicU64 = AtomicU64::new(0);
static LAST_TID: AtomicU64 = AtomicU64::new(0);
static LAST_PID: AtomicU64 = AtomicU64::new(0);
static LAST_CPU: AtomicU64 = AtomicU64::new(0);
static USER_SAMPLES: AtomicU64 = AtomicU64::new(0);
static KERNEL_SAMPLES: AtomicU64 = AtomicU64::new(0);
static NON_PROFILE_EVENTS: AtomicU64 = AtomicU64::new(0);
static PER_CPU: [AtomicU64; 256] = [const { AtomicU64::new(0) }; 256];
static PROCESS_IDS: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<u32>>> =
    std::sync::OnceLock::new();
static THREAD_IDS: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<u32>>> =
    std::sync::OnceLock::new();
static THREAD_TO_PROCESS: std::sync::OnceLock<
    std::sync::Mutex<std::collections::HashMap<u32, u32>>,
> = std::sync::OnceLock::new();

#[derive(Debug, Serialize)]
pub struct CaptureStats {
    status: &'static str,
    os: String,
    cpu: String,
    logical_processors: usize,
    elevated: bool,
    duration_seconds: f64,
    samples_received: u64,
    samples_per_second: f64,
    user_address_samples: u64,
    kernel_address_samples: u64,
    unique_logical_processors: usize,
    processor_histogram: Vec<u64>,
    distinct_processes: u64,
    distinct_threads: u64,
    last_sample: Option<SampleEvidence>,
    non_sample_events: u64,
    etw_events_lost: u32,
    real_time_buffers_lost: u32,
    capture_queue_overflow: u64,
    notes: Vec<&'static str>,
    events_by_processor: Vec<u64>,
}

#[derive(Debug, Serialize)]
pub struct Diagnostics {
    os: String,
    cpu: String,
    logical_processors: usize,
    elevated: bool,
    session: &'static str,
    elevation_required: bool,
    native_sampling_status: &'static str,
    note: &'static str,
}

pub fn diagnostics() -> Diagnostics {
    let elevated = is_elevated();
    Diagnostics {
        os: "Windows 11 x64".into(),
        cpu: cpu_name(),
        logical_processors: std::thread::available_parallelism()
            .map(usize::from)
            .unwrap_or(1),
        elevated,
        session: SESSION,
        elevation_required: !elevated,
        native_sampling_status: "not_attempted",
        note: "--diagnostics inspects local capabilities only and does not start or alter an ETW session.",
    }
}

#[derive(Debug, Serialize)]
struct SampleEvidence {
    instruction_pointer: String,
    thread_id: u32,
    process_id: u32,
    logical_processor: u16,
    timestamp_raw: i64,
}

pub fn run(duration: Duration) -> Result<CaptureStats, String> {
    reset_stats();
    let mut props = Properties::new(SESSION)?;
    let name = wide(SESSION);
    let mut handle = CONTROLTRACE_HANDLE { Value: 0 };
    let start = unsafe { StartTraceW(&mut handle, name.as_ptr(), props.as_mut_ptr()) };
    if start != 0 {
        return Err(explain_etw_error(
            "StartTraceW (system-wide kernel profile session)",
            start,
        ));
    }

    props.handle = handle.Value;
    let profile_interval = TRACE_PROFILE_INTERVAL {
        Source: 0,
        Interval: 10000,
    };
    let interval_result = unsafe {
        TraceSetInformation(
            handle,
            TraceSampledProfileIntervalInfo,
            (&profile_interval as *const TRACE_PROFILE_INTERVAL).cast(),
            size_of::<TRACE_PROFILE_INTERVAL>() as u32,
        )
    };
    if interval_result != 0 {
        stop_owned_session(&mut props, &name);
        return Err(format!(
            "ETW session started but Windows rejected the default profile interval ({}). Session was stopped. Try an elevated terminal.",
            explain_etw_error("TraceSetInformation", interval_result)
        ));
    }

    let mut logfile = make_logfile(&name);
    let consumer = unsafe { OpenTraceW(&mut logfile) };
    if consumer.Value == u64::MAX {
        let open_error = unsafe { windows_sys::Win32::Foundation::GetLastError() };
        stop_owned_session(&mut props, &name);
        return Err(explain_etw_error("OpenTraceW", open_error));
    }

    RUNNING.store(true, Ordering::Relaxed);
    let consumer_thread = thread::Builder::new()
        .name("cpuobserver-etw-consumer".into())
        .spawn(move || {
            let handle = consumer;
            unsafe { ProcessTrace(&handle, 1, ptr::null(), ptr::null()) }
        })
        .map_err(|e| {
            unsafe { windows_sys::Win32::System::Diagnostics::Etw::CloseTrace(consumer) };
            stop_owned_session(&mut props, &name);
            format!("could not start ETW consumer thread: {e}")
        })?;

    let started = Instant::now();
    while started.elapsed() < duration {
        thread::sleep(Duration::from_millis(100));
    }
    RUNNING.store(false, Ordering::Relaxed);
    stop_owned_session(&mut props, &name);
    let process_result = consumer_thread
        .join()
        .map_err(|_| "ETW consumer thread panicked".to_string())?;
    if process_result != 0 {
        return Err(explain_etw_error("ProcessTrace", process_result));
    }

    let events_lost = unsafe { (*props.props).EventsLost };
    let buffers_lost = unsafe { (*props.props).RealTimeBuffersLost };
    Ok(collect_stats(started.elapsed(), events_lost, buffers_lost))
}

unsafe extern "system" fn on_event(event: *mut EVENT_RECORD) {
    if event.is_null() || !RUNNING.load(Ordering::Relaxed) {
        return;
    }
    let event = unsafe { &*event };
    let header = &event.EventHeader;
    // PerfInfo/SampledProfile: provider opcode 46, payload { IP: u64, TID: u32, Count: u32 }.
    if !guid_equal(&header.ProviderId, &perf_info_guid()) || header.EventDescriptor.Opcode != 46 {
        NON_PROFILE_EVENTS.fetch_add(1, Ordering::Relaxed);
        return;
    }
    if event.UserData.is_null() || event.UserDataLength < 12 {
        return;
    }
    let payload = unsafe {
        std::slice::from_raw_parts(event.UserData.cast::<u8>(), event.UserDataLength as usize)
    };
    let ip = u64::from_le_bytes(payload[0..8].try_into().unwrap_or([0; 8]));
    let tid = u32::from_le_bytes(payload[8..12].try_into().unwrap_or([0; 4]));
    // The sampled TID in the payload is authoritative; the event header may identify
    // the kernel event writer, so PID attribution requires a later TID map.
    let sample_tid = if tid != 0 { tid } else { header.ThreadId };
    let pid = sample_process_id(sample_tid).unwrap_or(0);
    let cpu = unsafe { event.BufferContext.Anonymous.Anonymous.ProcessorNumber };
    let canonical_ip = if ip == 0 {
        // On some schemas the pointer-sized address is 32-bit; accept that representation.
        u32::from_le_bytes(payload[0..4].try_into().unwrap_or([0; 4])) as u64
    } else {
        ip
    };
    LAST_IP.store(canonical_ip, Ordering::Relaxed);
    LAST_TID.store(sample_tid as u64, Ordering::Relaxed);
    LAST_PID.store(pid as u64, Ordering::Relaxed);
    LAST_CPU.store(cpu as u64, Ordering::Relaxed);
    if let Some(counter) = PER_CPU.get(cpu as usize) {
        counter.fetch_add(1, Ordering::Relaxed);
    }
    PROCESS_IDS
        .get_or_init(Default::default)
        .lock()
        .unwrap()
        .insert(pid);
    THREAD_IDS
        .get_or_init(Default::default)
        .lock()
        .unwrap()
        .insert(sample_tid);
    if canonical_ip & (1u64 << 63) != 0 {
        KERNEL_SAMPLES.fetch_add(1, Ordering::Relaxed);
    } else {
        USER_SAMPLES.fetch_add(1, Ordering::Relaxed);
    }
    SAMPLES.fetch_add(1, Ordering::Relaxed);
}

fn make_logfile(name: &[u16]) -> EVENT_TRACE_LOGFILEW {
    let mut logfile: EVENT_TRACE_LOGFILEW = unsafe { std::mem::zeroed() };
    logfile.LoggerName = name.as_ptr() as *mut u16;
    logfile.Anonymous1.ProcessTraceMode =
        PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
    logfile.Anonymous2.EventRecordCallback = Some(on_event);
    logfile
}

fn perf_info_guid() -> GUID {
    GUID::from_u128(0xce1dbfb4_137e_4da6_87b0_3f59aa102cbc)
}

struct Properties {
    _storage: Vec<u64>,
    props: *mut EVENT_TRACE_PROPERTIES,
    handle: u64,
}

impl Properties {
    fn new(session: &str) -> Result<Self, String> {
        let name = wide(session);
        let offset = size_of::<EVENT_TRACE_PROPERTIES>();
        let byte_len = offset + name.len() * size_of::<u16>();
        let mut storage = vec![0u64; byte_len.div_ceil(size_of::<u64>())];
        let props = storage.as_mut_ptr().cast::<EVENT_TRACE_PROPERTIES>();
        unsafe {
            ptr::write_bytes(props.cast::<u8>(), 0, byte_len);
            (*props).Wnode.BufferSize = byte_len as u32;
            (*props).Wnode.Guid = SystemTraceControlGuid;
            (*props).Wnode.ClientContext = 1; // QPC timestamp clock
            (*props).Wnode.Flags = WNODE_FLAG_TRACED_GUID;
            (*props).BufferSize = 64;
            (*props).MinimumBuffers = 0;
            (*props).MaximumBuffers = 128;
            (*props).LogFileMode = EVENT_TRACE_REAL_TIME_MODE | EVENT_TRACE_SYSTEM_LOGGER_MODE;
            (*props).EnableFlags = EVENT_TRACE_FLAG_PROFILE
                | EVENT_TRACE_FLAG_PROCESS
                | EVENT_TRACE_FLAG_THREAD
                | EVENT_TRACE_FLAG_IMAGE_LOAD;
            (*props).FlushTimer = 1;
            (*props).LoggerNameOffset = offset as u32;
            ptr::copy_nonoverlapping(
                name.as_ptr(),
                storage.as_mut_ptr().cast::<u16>().add(offset / 2),
                name.len(),
            );
        }
        Ok(Self {
            _storage: storage,
            props,
            handle: 0,
        })
    }

    fn as_mut_ptr(&mut self) -> *mut EVENT_TRACE_PROPERTIES {
        self.props
    }
}

fn stop_owned_session(props: &mut Properties, name: &[u16]) {
    let handle = CONTROLTRACE_HANDLE {
        Value: props.handle,
    };
    let _ = unsafe { ControlTraceW(handle, name.as_ptr(), props.props, EVENT_TRACE_CONTROL_STOP) };
}

fn collect_stats(elapsed: Duration, lost: u32, realtime_lost: u32) -> CaptureStats {
    let samples = SAMPLES.load(Ordering::Relaxed);
    let cpu_count = std::thread::available_parallelism()
        .map(usize::from)
        .unwrap_or(1);
    let histogram: Vec<u64> = PER_CPU
        .iter()
        .take(cpu_count)
        .map(|value| value.load(Ordering::Relaxed))
        .collect();
    let distinct_cpus = histogram.iter().filter(|&&count| count > 0).count();
    let last_ip = LAST_IP.load(Ordering::Relaxed);
    CaptureStats {
        status: if samples > 0 {
            "samples_captured"
        } else {
            "no_samples"
        },
        os: std::env::var("OS").unwrap_or_else(|_| "Windows".into()),
        cpu: cpu_name(),
        logical_processors: cpu_count,
        elevated: is_elevated(),
        duration_seconds: elapsed.as_secs_f64(),
        samples_received: samples,
        samples_per_second: samples as f64 / elapsed.as_secs_f64().max(0.001),
        user_address_samples: USER_SAMPLES.load(Ordering::Relaxed),
        kernel_address_samples: KERNEL_SAMPLES.load(Ordering::Relaxed),
        unique_logical_processors: distinct_cpus,
        processor_histogram: histogram.clone(),
        distinct_processes: PROCESS_IDS
            .get()
            .map(|s| s.lock().unwrap().len() as u64)
            .unwrap_or(0),
        distinct_threads: THREAD_IDS
            .get()
            .map(|s| s.lock().unwrap().len() as u64)
            .unwrap_or(0),
        last_sample: (samples > 0).then(|| SampleEvidence {
            instruction_pointer: format!("0x{last_ip:016X}"),
            thread_id: LAST_TID.load(Ordering::Relaxed) as u32,
            process_id: LAST_PID.load(Ordering::Relaxed) as u32,
            logical_processor: LAST_CPU.load(Ordering::Relaxed) as u16,
            timestamp_raw: 0,
        }),
        non_sample_events: NON_PROFILE_EVENTS.load(Ordering::Relaxed),
        etw_events_lost: lost,
        real_time_buffers_lost: realtime_lost,
        capture_queue_overflow: 0,
        notes: vec![
            "CPU-01 probe only: lifecycle event rundown and sampled TID-to-PID attribution remain incomplete; PID is reported as 0 when unknown.",
            "Per-CPU histogram is collected; distinct PID/TID sets are preliminary and require lifecycle validation.",
            "User/kernel classification is an address-range heuristic and is reported as such.",
            "ETW profiling interval configuration may be denied or unsupported on this machine.",
        ],
        events_by_processor: histogram,
    }
}

fn reset_stats() {
    for value in [
        &SAMPLES,
        &LAST_IP,
        &LAST_TID,
        &LAST_PID,
        &LAST_CPU,
        &USER_SAMPLES,
        &KERNEL_SAMPLES,
        &NON_PROFILE_EVENTS,
    ] {
        value.store(0, Ordering::Relaxed);
    }
    for counter in &PER_CPU {
        counter.store(0, Ordering::Relaxed);
    }
    PROCESS_IDS
        .get_or_init(Default::default)
        .lock()
        .unwrap()
        .clear();
    THREAD_IDS
        .get_or_init(Default::default)
        .lock()
        .unwrap()
        .clear();
    THREAD_TO_PROCESS
        .get_or_init(Default::default)
        .lock()
        .unwrap()
        .clear();
}

fn sample_process_id(tid: u32) -> Option<u32> {
    THREAD_TO_PROCESS
        .get()
        .and_then(|map| map.lock().ok()?.get(&tid).copied())
}

fn wide(text: &str) -> Vec<u16> {
    OsStr::new(text).encode_wide().chain(Some(0)).collect()
}

fn explain_etw_error(api: &str, code: u32) -> String {
    let detail = match code {
        ERROR_ACCESS_DENIED => {
            "access denied; rerun from an elevated terminal (administrator membership alone is not elevation)"
        }
        ERROR_PRIVILEGE_NOT_HELD => {
            "the token lacks SeSystemProfilePrivilege (Profile system performance); an elevated token alone may not be sufficient if local/domain policy removes this user right"
        }
        ERROR_ALREADY_EXISTS => {
            "the system kernel logger is already owned by another trace session; CPU Observer left it untouched"
        }
        ERROR_INSUFFICIENT_BUFFER => "ETW rejected the properties buffer",
        _ => "Windows rejected the ETW operation",
    };
    format!("{api} failed with Windows error {code}: {detail}")
}

fn is_elevated() -> bool {
    unsafe {
        let token = windows_sys::Win32::System::Threading::GetCurrentProcess();
        let mut elevation = windows_sys::Win32::Security::TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut returned = 0;
        windows_sys::Win32::Security::GetTokenInformation(
            token,
            windows_sys::Win32::Security::TokenElevation,
            (&mut elevation as *mut windows_sys::Win32::Security::TOKEN_ELEVATION).cast(),
            size_of::<windows_sys::Win32::Security::TOKEN_ELEVATION>() as u32,
            &mut returned,
        ) != 0
            && elevation.TokenIsElevated != 0
    }
}

fn cpu_name() -> String {
    use windows_sys::Win32::System::Registry::{
        HKEY_LOCAL_MACHINE, KEY_READ, REG_SZ, RegCloseKey, RegOpenKeyExW, RegQueryValueExW,
    };
    let key_name = wide("HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0");
    let value_name = wide("ProcessorNameString");
    let mut key: windows_sys::Win32::System::Registry::HKEY = ptr::null_mut();
    let mut result = "Windows x86-64 CPU (name lookup unavailable)".to_string();
    unsafe {
        if RegOpenKeyExW(HKEY_LOCAL_MACHINE, key_name.as_ptr(), 0, KEY_READ, &mut key) == 0 {
            let mut kind = 0;
            let mut size = 0;
            if RegQueryValueExW(
                key,
                value_name.as_ptr(),
                ptr::null(),
                &mut kind,
                ptr::null_mut(),
                &mut size,
            ) == 0
                && kind == REG_SZ
            {
                let mut data = vec![0u16; (size as usize / 2).max(1)];
                if RegQueryValueExW(
                    key,
                    value_name.as_ptr(),
                    ptr::null(),
                    &mut kind,
                    data.as_mut_ptr().cast(),
                    &mut size,
                ) == 0
                {
                    result = String::from_utf16_lossy(&data)
                        .trim_end_matches('\0')
                        .trim()
                        .to_string();
                }
            }
            RegCloseKey(key);
        }
    }
    result
}

fn guid_equal(a: &GUID, b: &GUID) -> bool {
    a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4
}

#[allow(dead_code)]
fn _record_header_types(_: TRACE_LOGFILE_HEADER, _: PROCESSTRACE_HANDLE) {}
