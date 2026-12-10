use serde::Serialize;
use std::{
    ffi::OsStr,
    mem::size_of,
    os::windows::ffi::OsStrExt,
    ptr,
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    sync::mpsc::{SyncSender, TrySendError},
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
        ProcessTrace, StartTraceW, TRACE_LOGFILE_HEADER, WNODE_FLAG_TRACED_GUID,
    },
    core::GUID,
};

const SESSION_PREFIX: &str = "CPU Observer ETW Session";
const SAMPLE_IDENTITY_CAPACITY: usize = 262_144;
const PROCESS_ID_CAPACITY: usize = 100_000;
const THREAD_ID_CAPACITY: usize = 500_000;
const ERROR_ACCESS_DENIED: u32 = 5;
const ERROR_PRIVILEGE_NOT_HELD: u32 = 1314;
const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
const ERROR_ALREADY_EXISTS: u32 = 183;
const IMAGE_MAPPING_CAPACITY: usize = 100_000;

static RUNNING: AtomicBool = AtomicBool::new(true);
static SAMPLES: AtomicU64 = AtomicU64::new(0);
static LAST_IP: AtomicU64 = AtomicU64::new(0);
static LAST_TID: AtomicU64 = AtomicU64::new(0);
static LAST_PID: AtomicU64 = AtomicU64::new(0);
static LAST_CPU: AtomicU64 = AtomicU64::new(0);
static USER_SAMPLES: AtomicU64 = AtomicU64::new(0);
static KERNEL_SAMPLES: AtomicU64 = AtomicU64::new(0);
static NON_PROFILE_EVENTS: AtomicU64 = AtomicU64::new(0);
static UNKNOWN_PID_SAMPLES: AtomicU64 = AtomicU64::new(0);
static PER_CPU: [AtomicU64; 256] = [const { AtomicU64::new(0) }; 256];
static PROCESS_IDS: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<u32>>> =
    std::sync::OnceLock::new();
static THREAD_IDS: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<u32>>> =
    std::sync::OnceLock::new();
static PROCESS_ID_DROPS: AtomicU64 = AtomicU64::new(0);
static THREAD_ID_DROPS: AtomicU64 = AtomicU64::new(0);
static LIFECYCLE: std::sync::OnceLock<std::sync::Mutex<crate::lifecycle::LifecycleTracker>> =
    std::sync::OnceLock::new();
#[derive(Clone, Copy)]
struct SampleIdentity {
    process_id: u32,
    process_generation: Option<u64>,
    thread_generation: Option<u64>,
}
type SampleIdentityKey = (i64, u32);
static SAMPLE_IDENTITIES: std::sync::OnceLock<
    std::sync::Mutex<std::collections::HashMap<SampleIdentityKey, SampleIdentity>>,
> = std::sync::OnceLock::new();
static SAMPLE_SENDER: std::sync::OnceLock<std::sync::Mutex<Option<SyncSender<Sample>>>> =
    std::sync::OnceLock::new();
static STOP_REQUESTED: AtomicBool = AtomicBool::new(false);
static QUEUE_DROPS: AtomicU64 = AtomicU64::new(0);
static IMAGE_MAPPING_DROPS: AtomicU64 = AtomicU64::new(0);
static IMAGE_MAPPINGS: std::sync::OnceLock<std::sync::Mutex<Vec<LoadedImageMapping>>> =
    std::sync::OnceLock::new();

#[derive(Clone, Debug)]
pub struct Sample {
    pub timestamp_raw: i64,
    pub instruction_pointer: u64,
    pub thread_id: u32,
    pub process_id: u32,
    pub process_generation: Option<u64>,
    pub logical_processor: u16,
    pub thread_generation: Option<u64>,
}

#[derive(Clone, Debug)]
pub struct LoadedImageMapping {
    pub process_id: u32,
    pub process_generation: Option<u64>,
    pub base: u64,
    pub size: u32,
    pub name: String,
    pub image_path: String,
    pub timestamp: u32,
    pub checksum: u32,
    pub loaded_at_raw: i64,
    pub unloaded_at_raw: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct CaptureStats {
    pub build_id: &'static str,
    pub privilege_diagnostics: serde_json::Value,
    pub status: &'static str,
    pub os: String,
    pub cpu: String,
    pub logical_processors: usize,
    pub elevated: bool,
    pub duration_seconds: f64,
    pub samples_received: u64,
    pub samples_per_second: f64,
    pub user_address_samples: u64,
    pub kernel_address_samples: u64,
    pub unique_logical_processors: usize,
    pub processor_histogram: Vec<u64>,
    pub distinct_processes: u64,
    pub distinct_threads: u64,
    pub unknown_pid_samples: u64,
    pub last_sample: Option<SampleEvidence>,
    pub non_sample_events: u64,
    pub etw_events_lost: u32,
    pub real_time_buffers_lost: u32,
    pub session_shutdown_return: u32,
    pub capture_queue_overflow: u64,
    pub image_mapping_events_dropped: u64,
    pub process_lifecycle_records_dropped: u64,
    pub thread_lifecycle_records_dropped: u64,
    pub distinct_process_ids_dropped: u64,
    pub distinct_thread_ids_dropped: u64,
    pub retained_cache_counts: serde_json::Value,
    pub retention_limits: serde_json::Value,
    pub notes: Vec<&'static str>,
    pub events_by_processor: Vec<u64>,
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
        session: "CPU Observer ETW Session (unique name per capture)",
        elevation_required: !elevated,
        native_sampling_status: "not_attempted",
        note: "--diagnostics inspects local capabilities only and does not start or alter an ETW session.",
    }
}

pub fn token_report() -> serde_json::Value {
    token_diagnostics(false)
}

#[derive(Debug, Serialize)]
pub struct SampleEvidence {
    pub instruction_pointer: String,
    pub thread_id: u32,
    pub process_id: u32,
    pub logical_processor: u16,
    pub timestamp_raw: i64,
}

pub fn run(duration: Duration) -> Result<CaptureStats, String> {
    run_with_samples(duration, None)
}

pub fn run_with_samples(
    duration: Duration,
    sender: Option<SyncSender<Sample>>,
) -> Result<CaptureStats, String> {
    *SAMPLE_SENDER
        .get_or_init(|| std::sync::Mutex::new(None))
        .lock()
        .unwrap() = sender;
    let result = run_inner(duration);
    *SAMPLE_SENDER
        .get_or_init(|| std::sync::Mutex::new(None))
        .lock()
        .unwrap() = None;
    result
}

fn run_inner(duration: Duration) -> Result<CaptureStats, String> {
    reset_stats();
    if STOP_REQUESTED.load(Ordering::Relaxed) {
        return Err("capture cancelled before ETW session creation".into());
    }
    let token = token_diagnostics(true);
    if token["SeSystemProfilePrivilege"]["enabled"] != true {
        return Err(format!(
            "SeSystemProfilePrivilege activation/verification failed: {token}"
        ));
    }
    let session_guid = unique_session_guid()?;
    let session_name = format!(
        "{SESSION_PREFIX} {} {}",
        std::process::id(),
        guid_string(session_guid)
    );
    let mut props = Properties::new(&session_name, session_guid)?;
    let name = wide(&session_name);
    let mut handle = CONTROLTRACE_HANDLE { Value: 0 };
    let start = unsafe { StartTraceW(&mut handle, name.as_ptr(), props.as_mut_ptr()) };
    if start != 0 {
        return Err(explain_etw_error(
            "StartTraceW (system-wide kernel profile session)",
            start,
        ));
    }

    props.handle = handle.Value;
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
    while started.elapsed() < duration && !STOP_REQUESTED.load(Ordering::Relaxed) {
        thread::sleep(Duration::from_millis(100));
    }
    RUNNING.store(false, Ordering::Relaxed);
    let stop_return = stop_owned_session(&mut props, &name);
    let process_result = consumer_thread
        .join()
        .map_err(|_| "ETW consumer thread panicked".to_string())?;
    if process_result != 0 {
        return Err(explain_etw_error("ProcessTrace", process_result));
    }
    if stop_return != 0 {
        return Err(explain_etw_error("ControlTraceW(STOP)", stop_return));
    }

    let events_lost = unsafe { (*props.props).EventsLost };
    let buffers_lost = unsafe { (*props.props).RealTimeBuffersLost };
    Ok(collect_stats(
        started.elapsed(),
        events_lost,
        buffers_lost,
        stop_return,
        token,
    ))
}

pub fn request_stop() {
    STOP_REQUESTED.store(true, Ordering::Relaxed);
}

pub fn queue_overflow_count() -> u64 {
    QUEUE_DROPS.load(Ordering::Relaxed)
}

pub fn loaded_images_snapshot() -> Vec<LoadedImageMapping> {
    let mut images = IMAGE_MAPPINGS
        .get_or_init(Default::default)
        .lock()
        .map(|images| images.clone())
        .unwrap_or_default();
    for image in &mut images {
        image.process_generation = if image.process_id == 0 {
            None
        } else {
            process_generation_at(image.process_id, image.loaded_at_raw)
        };
    }
    images
}

pub fn refresh_sample_identity(sample: &mut Sample) {
    let late_identity = SAMPLE_IDENTITIES
        .get()
        .and_then(|identities| identities.lock().ok())
        .and_then(|identities| {
            identities
                .get(&(sample.timestamp_raw, sample.thread_id))
                .copied()
        });
    let identity = late_identity.or_else(|| {
        LIFECYCLE
            .get()
            .and_then(|tracker| tracker.lock().ok())
            .and_then(|tracker| tracker.identity_at(sample.thread_id, sample.timestamp_raw))
            .map(|(process_id, process_generation)| SampleIdentity {
                process_id,
                process_generation: Some(process_generation),
                thread_generation: LIFECYCLE
                    .get()
                    .and_then(|tracker| tracker.lock().ok())
                    .and_then(|tracker| {
                        tracker.thread_generation_at(
                            sample.thread_id,
                            process_id,
                            sample.timestamp_raw,
                        )
                    }),
            })
    });
    if let Some(identity) = identity {
        sample.process_id = identity.process_id;
        sample.process_generation = identity.process_generation;
        sample.thread_generation = identity.thread_generation;
    }
}

pub fn process_generation_at(pid: u32, timestamp: i64) -> Option<u64> {
    LIFECYCLE
        .get()?
        .lock()
        .ok()?
        .process_generation_at(pid, timestamp)
}

pub fn is_active_process_generation(pid: u32, generation: u64) -> bool {
    LIFECYCLE
        .get()
        .and_then(|tracker| tracker.lock().ok())
        .is_some_and(|tracker| tracker.is_active_generation(pid, generation))
}

pub fn is_active_thread_lifetime(tid: u32, pid: u32, generation: u64) -> bool {
    LIFECYCLE
        .get()
        .and_then(|tracker| tracker.lock().ok())
        .is_some_and(|tracker| tracker.is_active_thread_lifetime(tid, pid, generation))
}

pub fn is_active_image_mapping(
    pid: u32,
    generation: u64,
    base: u64,
    loaded_at: Option<i64>,
) -> bool {
    IMAGE_MAPPINGS
        .get()
        .and_then(|images| images.lock().ok())
        .is_some_and(|images| {
            images.iter().any(|image| {
                image.process_id == pid
                    && image.process_generation == Some(generation)
                    && image.base == base
                    && loaded_at.is_none_or(|loaded_at| image.loaded_at_raw == loaded_at)
                    && image.unloaded_at_raw.is_none()
            })
        })
}

unsafe extern "system" fn on_event(event: *mut EVENT_RECORD) {
    if event.is_null() || !RUNNING.load(Ordering::Relaxed) {
        return;
    }
    let event = unsafe { &*event };
    let header = &event.EventHeader;
    if guid_equal(&header.ProviderId, &process_guid()) {
        handle_process_event(event);
        NON_PROFILE_EVENTS.fetch_add(1, Ordering::Relaxed);
        return;
    }
    if guid_equal(&header.ProviderId, &thread_guid()) {
        handle_thread_event(event);
        NON_PROFILE_EVENTS.fetch_add(1, Ordering::Relaxed);
        return;
    }
    if guid_equal(&header.ProviderId, &image_load_guid()) {
        handle_image_event(event);
        NON_PROFILE_EVENTS.fetch_add(1, Ordering::Relaxed);
        return;
    }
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
    let identity = LIFECYCLE
        .get_or_init(Default::default)
        .lock()
        .ok()
        .and_then(|tracker| tracker.identity_at(sample_tid, header.TimeStamp));
    let (pid, process_generation) = identity
        .map(|(pid, generation)| (pid, Some(generation)))
        .unwrap_or((0, None));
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
    if pid != 0 {
        insert_capped_id(
            &mut PROCESS_IDS.get_or_init(Default::default).lock().unwrap(),
            pid,
            PROCESS_ID_CAPACITY,
            &PROCESS_ID_DROPS,
        );
    } else {
        UNKNOWN_PID_SAMPLES.fetch_add(1, Ordering::Relaxed);
    }
    insert_capped_id(
        &mut THREAD_IDS.get_or_init(Default::default).lock().unwrap(),
        sample_tid,
        THREAD_ID_CAPACITY,
        &THREAD_ID_DROPS,
    );
    if canonical_ip & (1u64 << 63) != 0 {
        KERNEL_SAMPLES.fetch_add(1, Ordering::Relaxed);
    } else {
        USER_SAMPLES.fetch_add(1, Ordering::Relaxed);
    }
    let sample = Sample {
        timestamp_raw: header.TimeStamp,
        instruction_pointer: canonical_ip,
        thread_id: sample_tid,
        process_id: pid,
        process_generation,
        logical_processor: cpu as u16,
        thread_generation: LIFECYCLE
            .get()
            .and_then(|tracker| tracker.lock().ok())
            .and_then(|tracker| tracker.thread_generation_at(sample_tid, pid, header.TimeStamp)),
    };
    if sample.process_id == 0 {
        let mut identities = SAMPLE_IDENTITIES
            .get_or_init(Default::default)
            .lock()
            .unwrap();
        if identities.len() >= SAMPLE_IDENTITY_CAPACITY {
            identities.clear();
        }
        identities.insert(
            (sample.timestamp_raw, sample.thread_id),
            SampleIdentity {
                process_id: sample.process_id,
                process_generation: sample.process_generation,
                thread_generation: sample.thread_generation,
            },
        );
    }
    if let Some(sender) = SAMPLE_SENDER
        .get()
        .and_then(|lock| lock.lock().ok()?.clone())
        && matches!(sender.try_send(sample), Err(TrySendError::Full(_)))
    {
        QUEUE_DROPS.fetch_add(1, Ordering::Relaxed);
    }
    SAMPLES.fetch_add(1, Ordering::Relaxed);
}

fn event_pointer_size(event: &EVENT_RECORD) -> usize {
    let flags = u32::from(event.EventHeader.Flags);
    if flags & windows_sys::Win32::System::Diagnostics::Etw::EVENT_HEADER_FLAG_32_BIT_HEADER != 0 {
        4
    } else if flags & windows_sys::Win32::System::Diagnostics::Etw::EVENT_HEADER_FLAG_64_BIT_HEADER
        != 0
    {
        8
    } else {
        size_of::<usize>()
    }
}

fn insert_capped_id(
    ids: &mut std::collections::HashSet<u32>,
    id: u32,
    capacity: usize,
    drops: &AtomicU64,
) {
    if ids.contains(&id) {
        return;
    }
    if ids.len() < capacity {
        ids.insert(id);
    } else {
        drops.fetch_add(1, Ordering::Relaxed);
    }
}

fn handle_process_event(event: &EVENT_RECORD) {
    let opcode = event.EventHeader.EventDescriptor.Opcode;
    if !matches!(opcode, 1 | 2 | 3 | 4 | 39) || event.UserData.is_null() {
        return;
    }
    let payload = unsafe {
        std::slice::from_raw_parts(event.UserData.cast::<u8>(), event.UserDataLength as usize)
    };
    let pointer_size = event_pointer_size(event);
    let Some((kernel_key, pid)) = parse_process_lifecycle(payload, pointer_size) else {
        return;
    };
    let mut lifecycle = LIFECYCLE.get_or_init(Default::default).lock().unwrap();
    match opcode {
        1 | 3 => {
            if lifecycle
                .process_start(pid, kernel_key, event.EventHeader.TimeStamp)
                .is_some()
            {
                if let Some(generation) =
                    lifecycle.ended_generation_at(pid, event.EventHeader.TimeStamp)
                {
                    close_images_for_process(pid, Some(generation), event.EventHeader.TimeStamp);
                } else {
                    close_images_for_process(pid, None, event.EventHeader.TimeStamp);
                }
            }
        }
        2 | 4 | 39 => {
            if let Some(generation) = lifecycle.process_end(pid, event.EventHeader.TimeStamp) {
                close_images_for_process(pid, Some(generation), event.EventHeader.TimeStamp);
            } else {
                close_images_for_process(pid, None, event.EventHeader.TimeStamp);
            }
        }
        _ => {}
    }
}

fn handle_thread_event(event: &EVENT_RECORD) {
    let opcode = event.EventHeader.EventDescriptor.Opcode;
    if !matches!(opcode, 1..=4) || event.UserData.is_null() {
        return;
    }
    let payload = unsafe {
        std::slice::from_raw_parts(event.UserData.cast::<u8>(), event.UserDataLength as usize)
    };
    let Some((pid, tid)) = parse_thread_lifecycle(payload) else {
        return;
    };
    let mut lifecycle = LIFECYCLE.get_or_init(Default::default).lock().unwrap();
    match opcode {
        1 | 3 => lifecycle.thread_start(tid, pid, event.EventHeader.TimeStamp),
        2 | 4 => lifecycle.thread_end(tid, pid, event.EventHeader.TimeStamp),
        _ => {}
    }
}

fn parse_process_lifecycle(payload: &[u8], pointer_size: usize) -> Option<(u64, u32)> {
    if pointer_size != 4 && pointer_size != 8 {
        return None;
    }
    let mut offset = 0;
    let key = read_pointer(payload, &mut offset, pointer_size)?;
    let pid = read_u32(payload, &mut offset)?;
    (pid != 0).then_some((key, pid))
}

fn parse_thread_lifecycle(payload: &[u8]) -> Option<(u32, u32)> {
    let mut offset = 0;
    let pid = read_u32(payload, &mut offset)?;
    let tid = read_u32(payload, &mut offset)?;
    (pid != 0 && tid != 0).then_some((pid, tid))
}

fn close_images_for_process(pid: u32, generation: Option<u64>, timestamp: i64) {
    let Some(images) = IMAGE_MAPPINGS.get() else {
        return;
    };
    if let Ok(mut images) = images.lock() {
        for image in images.iter_mut().filter(|image| {
            image.process_id == pid
                && (generation.is_none_or(|generation| {
                    image.process_generation.is_none()
                        || image.process_generation == Some(generation)
                }))
                && image.loaded_at_raw <= timestamp
                && image.unloaded_at_raw.is_none()
        }) {
            image.unloaded_at_raw = Some(timestamp);
        }
    }
}

fn process_guid() -> GUID {
    GUID::from_u128(0x3d6fa8d0_fe05_11d0_9dda_00c04fd7ba7c)
}

fn thread_guid() -> GUID {
    GUID::from_u128(0x3d6fa8d1_fe05_11d0_9dda_00c04fd7ba7c)
}

#[derive(Debug, PartialEq, Eq)]
struct ParsedImageEvent {
    base: u64,
    size: u32,
    process_id: u32,
    checksum: u32,
    timestamp: u32,
    path: String,
}

fn parse_image_event(payload: &[u8], pointer_size: usize) -> Option<ParsedImageEvent> {
    if pointer_size != 4 && pointer_size != 8 {
        return None;
    }
    let mut offset = 0usize;
    let base = read_pointer(payload, &mut offset, pointer_size)?;
    let size = u32::try_from(read_pointer(payload, &mut offset, pointer_size)?).ok()?;
    let process_id = read_u32(payload, &mut offset)?;
    let checksum = read_u32(payload, &mut offset)?;
    let timestamp = read_u32(payload, &mut offset)?;
    let _reserved0 = read_u32(payload, &mut offset)?;
    let _default_base = read_pointer(payload, &mut offset, pointer_size)?;
    for _ in 0..4 {
        let _reserved = read_u32(payload, &mut offset)?;
    }
    let string_bytes = payload.get(offset..)?;
    let (utf16_bytes, _) = string_bytes.as_chunks::<2>();
    let utf16 = utf16_bytes
        .iter()
        .map(|unit| u16::from_le_bytes(*unit))
        .take_while(|unit| *unit != 0)
        .collect::<Vec<_>>();
    if base == 0 || size == 0 || utf16.is_empty() {
        return None;
    }
    let path = String::from_utf16_lossy(&utf16);
    let name = std::path::Path::new(&path)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.clone());
    Some(ParsedImageEvent {
        base,
        size,
        process_id,
        checksum,
        timestamp,
        path: format!("{name}\0{path}"),
    })
}

fn read_pointer(payload: &[u8], offset: &mut usize, pointer_size: usize) -> Option<u64> {
    let end = offset.checked_add(pointer_size)?;
    let bytes = payload.get(*offset..end)?;
    *offset = end;
    Some(if pointer_size == 4 {
        u32::from_le_bytes(bytes.try_into().ok()?) as u64
    } else {
        u64::from_le_bytes(bytes.try_into().ok()?)
    })
}

fn read_u32(payload: &[u8], offset: &mut usize) -> Option<u32> {
    let end = offset.checked_add(4)?;
    let value = u32::from_le_bytes(payload.get(*offset..end)?.try_into().ok()?);
    *offset = end;
    Some(value)
}

fn handle_image_event(event: &EVENT_RECORD) {
    let pointer_size = event_pointer_size(event);
    if event.UserData.is_null() {
        return;
    }
    let payload = unsafe {
        std::slice::from_raw_parts(event.UserData.cast::<u8>(), event.UserDataLength as usize)
    };
    let Some(parsed) = parse_image_event(payload, pointer_size) else {
        return;
    };
    let generation = if parsed.process_id == 0 {
        None
    } else {
        process_generation_at(parsed.process_id, event.EventHeader.TimeStamp)
    };
    let images = IMAGE_MAPPINGS.get_or_init(Default::default);
    let Ok(mut images) = images.lock() else {
        return;
    };
    match event.EventHeader.EventDescriptor.Opcode {
        2 | 4 => {
            if let Some(image) = images.iter_mut().rev().find(|image| {
                image.process_id == parsed.process_id
                    && image.base == parsed.base
                    && image.loaded_at_raw <= event.EventHeader.TimeStamp
                    && (generation.is_none()
                        || image.process_generation.is_none()
                        || image.process_generation == generation)
                    && image.unloaded_at_raw.is_none()
            }) {
                image.unloaded_at_raw = Some(event.EventHeader.TimeStamp);
            }
        }
        3 | 10 => {
            if images.len() >= IMAGE_MAPPING_CAPACITY {
                IMAGE_MAPPING_DROPS.fetch_add(1, Ordering::Relaxed);
                return;
            }
            let (name, image_path) = parsed
                .path
                .split_once('\0')
                .map(|(name, path)| (name.to_string(), path.to_string()))
                .unwrap_or_else(|| (parsed.path.clone(), parsed.path));
            images.push(LoadedImageMapping {
                process_id: parsed.process_id,
                process_generation: generation,
                base: parsed.base,
                size: parsed.size,
                name,
                image_path,
                timestamp: parsed.timestamp,
                checksum: parsed.checksum,
                loaded_at_raw: event.EventHeader.TimeStamp,
                unloaded_at_raw: None,
            });
        }
        _ => {}
    }
}

fn image_load_guid() -> GUID {
    GUID::from_u128(0x2cb15d1d_5fc1_11d2_abe1_00a0c911f518)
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
    fn new(session: &str, session_guid: GUID) -> Result<Self, String> {
        let name = wide(session);
        let offset = size_of::<EVENT_TRACE_PROPERTIES>();
        let byte_len = offset + name.len() * size_of::<u16>();
        let mut storage = vec![0u64; byte_len.div_ceil(size_of::<u64>())];
        let props = storage.as_mut_ptr().cast::<EVENT_TRACE_PROPERTIES>();
        unsafe {
            ptr::write_bytes(props.cast::<u8>(), 0, byte_len);
            (*props).Wnode.BufferSize = (storage.len() * size_of::<u64>()) as u32;
            (*props).Wnode.Guid = session_guid;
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

fn unique_session_guid() -> Result<GUID, String> {
    let mut guid = GUID::default();
    let result = unsafe { windows_sys::Win32::System::Com::CoCreateGuid(&mut guid) };
    if result != 0 {
        return Err(format!(
            "CoCreateGuid failed with HRESULT 0x{:08X}",
            result as u32
        ));
    }
    Ok(guid)
}

fn guid_string(guid: GUID) -> String {
    format!(
        "{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}",
        guid.data1,
        guid.data2,
        guid.data3,
        guid.data4[0],
        guid.data4[1],
        guid.data4[2],
        guid.data4[3],
        guid.data4[4],
        guid.data4[5],
        guid.data4[6],
        guid.data4[7]
    )
}

fn stop_owned_session(props: &mut Properties, name: &[u16]) -> u32 {
    let handle = CONTROLTRACE_HANDLE {
        Value: props.handle,
    };
    unsafe { ControlTraceW(handle, name.as_ptr(), props.props, EVENT_TRACE_CONTROL_STOP) }
}

fn collect_stats(
    elapsed: Duration,
    lost: u32,
    realtime_lost: u32,
    stop_return: u32,
    privilege_diagnostics: serde_json::Value,
) -> CaptureStats {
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
    let (process_lifecycle_records_dropped, thread_lifecycle_records_dropped) = LIFECYCLE
        .get()
        .and_then(|tracker| tracker.lock().ok())
        .map_or((0, 0), |tracker| tracker.lifetime_drops());
    let lifecycle_counts = LIFECYCLE
        .get()
        .and_then(|tracker| tracker.lock().ok())
        .map_or((0, 0, 0, 0), |tracker| tracker.record_counts());
    let process_ids = PROCESS_IDS
        .get()
        .and_then(|ids| ids.lock().ok())
        .map_or(0, |ids| ids.len());
    let thread_ids = THREAD_IDS
        .get()
        .and_then(|ids| ids.lock().ok())
        .map_or(0, |ids| ids.len());
    let sample_identity_records = SAMPLE_IDENTITIES
        .get()
        .and_then(|ids| ids.lock().ok())
        .map_or(0, |ids| ids.len());
    let image_mapping_records = IMAGE_MAPPINGS
        .get()
        .and_then(|images| images.lock().ok())
        .map_or(0, |images| images.len());
    CaptureStats {
        build_id: env!("ETW_PROBE_BUILD_ID"),
        privilege_diagnostics,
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
        unknown_pid_samples: UNKNOWN_PID_SAMPLES.load(Ordering::Relaxed),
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
        session_shutdown_return: stop_return,
        capture_queue_overflow: QUEUE_DROPS.load(Ordering::Relaxed),
        image_mapping_events_dropped: IMAGE_MAPPING_DROPS.load(Ordering::Relaxed),
        process_lifecycle_records_dropped,
        thread_lifecycle_records_dropped,
        distinct_process_ids_dropped: PROCESS_ID_DROPS.load(Ordering::Relaxed),
        distinct_thread_ids_dropped: THREAD_ID_DROPS.load(Ordering::Relaxed),
        retained_cache_counts: serde_json::json!({
            "distinct_process_ids": process_ids,
            "distinct_thread_ids": thread_ids,
            "distinct_process_id_drops": PROCESS_ID_DROPS.load(Ordering::Relaxed),
            "distinct_thread_id_drops": THREAD_ID_DROPS.load(Ordering::Relaxed),
            "process_lifetimes": lifecycle_counts.0,
            "thread_lifetimes": lifecycle_counts.1,
            "pending_process_ends": lifecycle_counts.2,
            "pending_thread_ends": lifecycle_counts.3,
            "late_sample_identities": sample_identity_records,
            "image_mappings": image_mapping_records
        }),
        retention_limits: serde_json::json!({
            "distinct_process_ids": PROCESS_ID_CAPACITY,
            "distinct_thread_ids": THREAD_ID_CAPACITY,
            "process_lifetimes": crate::lifecycle::PROCESS_LIFETIME_CAPACITY,
            "thread_lifetimes": crate::lifecycle::THREAD_LIFETIME_CAPACITY,
            "pending_process_ends": crate::lifecycle::PENDING_PROCESS_END_CAPACITY,
            "pending_thread_ends": crate::lifecycle::PENDING_THREAD_END_CAPACITY,
            "late_sample_identities": SAMPLE_IDENTITY_CAPACITY,
            "image_mappings": IMAGE_MAPPING_CAPACITY
        }),
        notes: vec![
            "Production capture is real ETW sampled-profile data; samples are not a complete instruction trace.",
            "PID/TID attribution uses timestamped ETW process/thread lifecycle intervals; unmatched identities remain 0 and lifecycle history is capacity bounded.",
            "Identity and image caches have fixed capacities; cache limit counters indicate when distinct IDs or lifecycle records could not be retained.",
            "Per-CPU histogram reports sampled CPUs; controlled affinity coverage depends on the workload used for this run.",
            "User/kernel classification is an address-range heuristic and is reported as such.",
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
        &UNKNOWN_PID_SAMPLES,
    ] {
        value.store(0, Ordering::Relaxed);
    }
    QUEUE_DROPS.store(0, Ordering::Relaxed);
    PROCESS_ID_DROPS.store(0, Ordering::Relaxed);
    THREAD_ID_DROPS.store(0, Ordering::Relaxed);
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
    LIFECYCLE
        .get_or_init(Default::default)
        .lock()
        .unwrap()
        .reset();
    SAMPLE_IDENTITIES
        .get_or_init(Default::default)
        .lock()
        .unwrap()
        .clear();
    IMAGE_MAPPINGS
        .get_or_init(Default::default)
        .lock()
        .unwrap()
        .clear();
    IMAGE_MAPPING_DROPS.store(0, Ordering::Relaxed);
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
    token_diagnostics(false)["elevated"]
        .as_bool()
        .unwrap_or(false)
}

fn token_diagnostics(enable_privilege: bool) -> serde_json::Value {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, ERROR_NOT_ALL_ASSIGNED, GetLastError, LUID},
        Security::{
            AdjustTokenPrivileges, GetTokenInformation, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW,
            SE_PRIVILEGE_ENABLED, TOKEN_ADJUST_PRIVILEGES, TOKEN_ELEVATION, TOKEN_PRIVILEGES,
            TOKEN_QUERY, TokenElevation, TokenElevationType, TokenPrivileges,
        },
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    };
    unsafe {
        let mut token = ptr::null_mut();
        if OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_QUERY | TOKEN_ADJUST_PRIVILEGES,
            &mut token,
        ) == 0
        {
            return serde_json::json!({"error":"OpenProcessToken failed", "win32":GetLastError()});
        }
        let mut elevation = TOKEN_ELEVATION::default();
        let mut returned = 0;
        let elevation_ok = GetTokenInformation(
            token,
            TokenElevation,
            (&mut elevation as *mut TOKEN_ELEVATION).cast(),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut returned,
        ) != 0;
        let mut elevation_type = 0i32;
        let type_ok = GetTokenInformation(
            token,
            TokenElevationType,
            (&mut elevation_type as *mut i32).cast(),
            size_of::<i32>() as u32,
            &mut returned,
        ) != 0;
        let name = wide("SeSystemProfilePrivilege");
        let mut luid = LUID::default();
        let looked_up = LookupPrivilegeValueW(ptr::null(), name.as_ptr(), &mut luid) != 0;
        let mut bytes = vec![0u64; 512];
        let mut size = 0u32;
        let query_ok = GetTokenInformation(
            token,
            TokenPrivileges,
            bytes.as_mut_ptr().cast(),
            (bytes.len() * 8) as u32,
            &mut size,
        ) != 0;
        let mut present = false;
        let mut enabled = false;
        if query_ok {
            let tp = bytes.as_ptr().cast::<TOKEN_PRIVILEGES>();
            let entry_offset = std::mem::offset_of!(TOKEN_PRIVILEGES, Privileges);
            let required = entry_offset
                .saturating_add((*tp).PrivilegeCount as usize * size_of::<LUID_AND_ATTRIBUTES>());
            if size as usize >= required && required <= bytes.len() * size_of::<u64>() {
                let entries = std::slice::from_raw_parts(
                    (*tp).Privileges.as_ptr(),
                    (*tp).PrivilegeCount as usize,
                );
                if let Some(state) = privilege_enabled(entries, luid) {
                    present = true;
                    enabled = state;
                }
            }
        }
        let mut adjust_win32 = 0u32;
        let mut adjust_return = false;
        if enable_privilege && looked_up && present && !enabled {
            let state = TOKEN_PRIVILEGES {
                PrivilegeCount: 1,
                Privileges: [LUID_AND_ATTRIBUTES {
                    Luid: luid,
                    Attributes: SE_PRIVILEGE_ENABLED,
                }],
            };
            windows_sys::Win32::Foundation::SetLastError(0);
            adjust_return =
                AdjustTokenPrivileges(token, 0, &state, 0, ptr::null_mut(), ptr::null_mut()) != 0;
            adjust_win32 = GetLastError();
        }
        // AdjustTokenPrivileges may return success while ERROR_NOT_ALL_ASSIGNED is
        // set. Re-read TokenPrivileges from this exact process token to verify the
        // final enabled bit instead of trusting the API's BOOL return value.
        if looked_up {
            let mut verify = vec![0u64; 512];
            let mut verify_size = 0u32;
            if GetTokenInformation(
                token,
                TokenPrivileges,
                verify.as_mut_ptr().cast(),
                (verify.len() * size_of::<u64>()) as u32,
                &mut verify_size,
            ) != 0
            {
                let tp = verify.as_ptr().cast::<TOKEN_PRIVILEGES>();
                let entry_offset = std::mem::offset_of!(TOKEN_PRIVILEGES, Privileges);
                let required = entry_offset.saturating_add(
                    (*tp).PrivilegeCount as usize * size_of::<LUID_AND_ATTRIBUTES>(),
                );
                if verify_size as usize >= required {
                    let entries = std::slice::from_raw_parts(
                        (*tp).Privileges.as_ptr(),
                        (*tp).PrivilegeCount as usize,
                    );
                    if let Some(state) = privilege_enabled(entries, luid) {
                        present = true;
                        enabled = state;
                    }
                }
            }
        }
        CloseHandle(token);
        serde_json::json!({"elevation_query_ok":elevation_ok,"elevated":elevation.TokenIsElevated!=0,"elevation_type_query_ok":type_ok,"elevation_type":elevation_type,"privileges_query_ok":query_ok,"SeSystemProfilePrivilege":{"lookup_ok":looked_up,"present":present,"enabled":enabled,"activation_attempted":enable_privilege,"adjust_api_return":adjust_return,"adjust_last_error":adjust_win32,"not_all_assigned":adjust_win32==ERROR_NOT_ALL_ASSIGNED}})
    }
}

fn privilege_enabled(
    entries: &[windows_sys::Win32::Security::LUID_AND_ATTRIBUTES],
    luid: windows_sys::Win32::Foundation::LUID,
) -> Option<bool> {
    entries
        .iter()
        .find(|entry| entry.Luid.LowPart == luid.LowPart && entry.Luid.HighPart == luid.HighPart)
        .map(|entry| entry.Attributes & windows_sys::Win32::Security::SE_PRIVILEGE_ENABLED != 0)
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

#[cfg(test)]
mod native_layout_tests {
    use super::*;

    #[test]
    fn token_privilege_entries_use_native_luid_and_attributes_stride() {
        use windows_sys::Win32::Security::{LUID_AND_ATTRIBUTES, TOKEN_PRIVILEGES};
        assert_eq!(size_of::<LUID_AND_ATTRIBUTES>(), 12);
        assert_eq!(std::mem::offset_of!(TOKEN_PRIVILEGES, Privileges), 4);
    }

    #[test]
    fn privilege_enabled_state_comes_from_the_verified_token_snapshot() {
        use windows_sys::Win32::{Foundation::LUID, Security::LUID_AND_ATTRIBUTES};
        let target = LUID {
            LowPart: 77,
            HighPart: 3,
        };
        let unrelated = LUID {
            LowPart: 12,
            HighPart: 0,
        };
        let snapshot = [
            LUID_AND_ATTRIBUTES {
                Luid: unrelated,
                Attributes: windows_sys::Win32::Security::SE_PRIVILEGE_ENABLED,
            },
            LUID_AND_ATTRIBUTES {
                Luid: target,
                Attributes: 0,
            },
        ];
        // Even if AdjustTokenPrivileges returned TRUE, the observed snapshot says disabled.
        assert_eq!(privilege_enabled(&snapshot, target), Some(false));
        let activated = [LUID_AND_ATTRIBUTES {
            Luid: target,
            Attributes: windows_sys::Win32::Security::SE_PRIVILEGE_ENABLED,
        }];
        assert_eq!(privilege_enabled(&activated, target), Some(true));
        assert_eq!(privilege_enabled(&activated, unrelated), None);
    }

    #[test]
    fn distinct_identity_sets_stop_growing_at_their_limits() {
        let mut ids = std::collections::HashSet::new();
        let drops = AtomicU64::new(0);
        insert_capped_id(&mut ids, 1, 2, &drops);
        insert_capped_id(&mut ids, 1, 2, &drops);
        insert_capped_id(&mut ids, 2, 2, &drops);
        insert_capped_id(&mut ids, 3, 2, &drops);
        assert_eq!(ids.len(), 2);
        assert_eq!(drops.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn etw_session_uses_custom_system_logger_configuration_and_default_interval() {
        let guid1 = unique_session_guid().unwrap();
        let guid2 = unique_session_guid().unwrap();
        assert!(!guid_equal(&guid1, &guid2));
        let session = format!("{SESSION_PREFIX} test {}", guid_string(guid1));
        let props = Properties::new(&session, guid1).unwrap();
        unsafe {
            assert_eq!(size_of::<EVENT_TRACE_PROPERTIES>(), 120);
            assert_eq!(std::mem::align_of::<EVENT_TRACE_PROPERTIES>(), 8);
            assert!(guid_equal(&(*props.props).Wnode.Guid, &guid1));
            let system_guid = GUID::from_u128(0x9e814aad_3204_11d2_9a82_006008a86939);
            assert!(!guid_equal(&guid1, &system_guid));
            assert_eq!(
                (*props.props).LoggerNameOffset as usize,
                size_of::<EVENT_TRACE_PROPERTIES>()
            );
            assert_eq!((*props.props).LogFileNameOffset, 0);
            assert_eq!(
                (*props.props).EnableFlags & EVENT_TRACE_FLAG_PROFILE,
                EVENT_TRACE_FLAG_PROFILE
            );
            assert_eq!(
                (*props.props).LogFileMode,
                EVENT_TRACE_REAL_TIME_MODE | EVENT_TRACE_SYSTEM_LOGGER_MODE
            );
            assert_eq!(
                (*props.props).Wnode.BufferSize as usize,
                props._storage.len() * size_of::<u64>()
            );
            assert_eq!((*props.props).Wnode.ClientContext, 1);
            assert_eq!((*props.props).Wnode.Flags, WNODE_FLAG_TRACED_GUID);
            assert_eq!((*props.props).BufferSize, 64);
            assert_eq!((*props.props).MinimumBuffers, 0);
            assert_eq!((*props.props).MaximumBuffers, 128);
            let name = props
                ._storage
                .as_ptr()
                .cast::<u16>()
                .add(size_of::<EVENT_TRACE_PROPERTIES>() / 2);
            let units = session.encode_utf16().count();
            assert_eq!(*name.add(units), 0);
        }
    }

    fn append_pointer(payload: &mut Vec<u8>, pointer_size: usize, value: u64) {
        if pointer_size == 4 {
            payload.extend_from_slice(&(value as u32).to_le_bytes());
        } else {
            payload.extend_from_slice(&value.to_le_bytes());
        }
    }

    fn image_event_payload(pointer_size: usize) -> Vec<u8> {
        let mut payload = Vec::new();
        append_pointer(&mut payload, pointer_size, 0x1800_0000);
        append_pointer(&mut payload, pointer_size, 0x3000);
        payload.extend_from_slice(&4242u32.to_le_bytes());
        payload.extend_from_slice(&0x8765_4321u32.to_le_bytes());
        payload.extend_from_slice(&0x1234_5678u32.to_le_bytes());
        payload.extend_from_slice(&0u32.to_le_bytes());
        append_pointer(&mut payload, pointer_size, 0x1400_0000);
        for _ in 0..4 {
            payload.extend_from_slice(&0u32.to_le_bytes());
        }
        payload.extend(
            "C:\\app\\controlled.exe"
                .encode_utf16()
                .flat_map(u16::to_le_bytes),
        );
        payload.extend_from_slice(&0u16.to_le_bytes());
        payload
    }

    #[test]
    fn image_load_event_parser_respects_32_and_64_bit_pointer_widths() {
        for pointer_size in [4, 8] {
            let parsed =
                parse_image_event(&image_event_payload(pointer_size), pointer_size).unwrap();
            assert_eq!(parsed.base, 0x1800_0000);
            assert_eq!(parsed.size, 0x3000);
            assert_eq!(parsed.process_id, 4242);
            assert_eq!(parsed.checksum, 0x8765_4321);
            assert_eq!(parsed.timestamp, 0x1234_5678);
            assert_eq!(parsed.path, "controlled.exe\0C:\\app\\controlled.exe");
        }
    }

    #[test]
    fn image_load_event_parser_rejects_invalid_pointer_width_and_truncated_payload() {
        assert!(parse_image_event(&[], 2).is_none());
        assert!(parse_image_event(&[0; 24], 8).is_none());
    }

    #[test]
    fn process_and_thread_lifecycle_parsers_respect_pointer_width_and_payload_fields() {
        for pointer_size in [4, 8] {
            let mut process = Vec::new();
            append_pointer(&mut process, pointer_size, 0xDEAD_BEEF);
            process.extend_from_slice(&4242u32.to_le_bytes());
            assert_eq!(
                parse_process_lifecycle(&process, pointer_size),
                Some((0xDEAD_BEEF, 4242))
            );
            assert!(parse_process_lifecycle(&process[..process.len() - 1], pointer_size).is_none());
        }
        assert_eq!(
            parse_thread_lifecycle(&[0x92, 0x10, 0, 0, 0x34, 0x12, 0, 0]),
            Some((4242, 4660))
        );
        assert!(parse_thread_lifecycle(&[0; 7]).is_none());
        assert!(parse_process_lifecycle(&[0; 12], 2).is_none());
    }
}
