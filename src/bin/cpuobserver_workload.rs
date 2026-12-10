use std::{
    arch::asm,
    hint::black_box,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

fn main() {
    if let Err(error) = run() {
        eprintln!("cpuobserver_workload: {error}");
        std::process::exit(1);
    }
}

#[cfg(target_arch = "x86_64")]
#[unsafe(no_mangle)]
#[inline(never)]
fn cpuobserver_known_sequence(mut value: u64) -> u64 {
    unsafe {
        asm!(
            "add {value}, 3",
            "xor {value}, 1",
            "imul {value}, {value}, 7",
            value = inout(reg) value,
            options(nomem, nostack)
        );
    }
    value
}

#[cfg(target_arch = "x86")]
#[unsafe(no_mangle)]
#[inline(never)]
fn cpuobserver_known_sequence(mut value: u32) -> u32 {
    unsafe {
        asm!(
            "add {value}, 3",
            "xor {value}, 1",
            "imul {value}, {value}, 7",
            value = inout(reg) value,
            options(nomem, nostack)
        );
    }
    value
}

#[cfg(target_arch = "x86_64")]
type WorkValue = u64;
#[cfg(target_arch = "x86")]
type WorkValue = u32;

fn run() -> Result<(), String> {
    let arguments = std::env::args().skip(1).collect::<Vec<_>>();
    if arguments.first().map(String::as_str) == Some("--version") {
        println!(
            "CPU Observer workload helper v{} build={} built_unix={}",
            env!("CARGO_PKG_VERSION"),
            env!("ETW_PROBE_BUILD_ID"),
            env!("ETW_PROBE_BUILD_TIME")
        );
        return Ok(());
    }
    if arguments.first().map(String::as_str) == Some("--ephemeral-child") {
        let seconds = arguments
            .get(1)
            .map(|value| value.parse::<u64>())
            .transpose()
            .map_err(|error| error.to_string())?
            .unwrap_or(2);
        return run_ephemeral_child(seconds);
    }
    let seconds = arguments
        .first()
        .map(|value| value.parse::<u64>())
        .transpose()
        .map_err(|error| error.to_string())?
        .unwrap_or(70);
    let cpus = thread::available_parallelism()
        .map(usize::from)
        .unwrap_or(1);
    let deadline = Instant::now() + Duration::from_secs(seconds);
    let started = Instant::now();
    let (sender, receiver) = mpsc::channel();
    println!(
        "Controlled workload PID={} build={} duration={}s logical_processors={} pinned_workers={} known_function=cpuobserver_known_sequence at=0x{:016X}",
        std::process::id(),
        env!("ETW_PROBE_BUILD_ID"),
        seconds,
        cpus,
        cpus,
        cpuobserver_known_sequence as *const () as usize
    );
    let mut workers = Vec::with_capacity(cpus);
    for cpu in 0..cpus {
        let tx = sender.clone();
        workers.push(thread::spawn(move || {
            #[cfg(windows)]
            let affinity_result = unsafe {
                use windows_sys::Win32::System::Threading::{
                    GetCurrentThread, SetThreadAffinityMask,
                };
                let mask = 1usize.checked_shl(cpu as u32).unwrap_or(0);
                if mask == 0 || SetThreadAffinityMask(GetCurrentThread(), mask) == 0 {
                    Err(windows_sys::Win32::Foundation::GetLastError())
                } else {
                    Ok(())
                }
            };
            #[cfg(not(windows))]
            let affinity_result: Result<(), u32> = Err(0);
            let _ = tx.send((cpu, affinity_result));

            let mut value = cpu as WorkValue + 1;
            while Instant::now() < deadline {
                value = cpuobserver_known_sequence(value);
                black_box(value);
            }
        }));
    }
    drop(sender);
    for _ in 0..cpus {
        match receiver.recv() {
            Ok((cpu, Ok(()))) => println!("worker CPU {cpu}: affinity set"),
            Ok((cpu, Err(code))) => {
                println!("worker CPU {cpu}: affinity failed, Windows error {code}")
            }
            Err(error) => return Err(error.to_string()),
        }
    }
    let mut next_ephemeral_at = Duration::from_secs(5);
    let mut next_ephemeral_index = 0u32;
    let mut ephemeral_children = Vec::new();
    while Instant::now() < deadline {
        if started.elapsed() >= next_ephemeral_at {
            let child =
                std::process::Command::new(std::env::current_exe().map_err(|e| e.to_string())?)
                    .arg("--ephemeral-child")
                    .arg("2")
                    .spawn()
                    .map_err(|e| format!("could not launch short-lived workload process: {e}"))?;
            println!(
                "short-lived workload process {} started at +{}s (case {})",
                child.id(),
                started.elapsed().as_secs(),
                next_ephemeral_index
            );
            ephemeral_children.push(child);
            next_ephemeral_index += 1;
            next_ephemeral_at += Duration::from_secs(12);
        }
        thread::sleep(Duration::from_millis(100));
    }
    for worker in workers {
        worker
            .join()
            .map_err(|_| "worker thread panicked".to_string())?;
    }
    for mut child in ephemeral_children {
        let status = child
            .wait()
            .map_err(|e| format!("could not wait for short-lived process: {e}"))?;
        if !status.success() {
            return Err(format!("short-lived workload process exited with {status}"));
        }
    }
    println!("Controlled workload complete");
    Ok(())
}

fn run_ephemeral_child(seconds: u64) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(seconds);
    let mut value = std::process::id() as WorkValue;
    while Instant::now() < deadline {
        value = cpuobserver_known_sequence(value);
        black_box(value);
    }
    println!(
        "short-lived workload complete PID={} known_function=cpuobserver_known_sequence at=0x{:016X}",
        std::process::id(),
        cpuobserver_known_sequence as *const () as usize
    );
    Ok(())
}
