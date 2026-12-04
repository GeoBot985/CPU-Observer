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

fn run() -> Result<(), String> {
    if std::env::args().nth(1).as_deref() == Some("--version") {
        println!(
            "CPU Observer workload helper v{} build={} built_unix={}",
            env!("CARGO_PKG_VERSION"),
            env!("ETW_PROBE_BUILD_ID"),
            env!("ETW_PROBE_BUILD_TIME")
        );
        return Ok(());
    }
    let seconds = std::env::args()
        .nth(1)
        .map(|value| value.parse::<u64>())
        .transpose()
        .map_err(|error| error.to_string())?
        .unwrap_or(70);
    let cpus = thread::available_parallelism()
        .map(usize::from)
        .unwrap_or(1);
    let deadline = Instant::now() + Duration::from_secs(seconds);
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

            let mut value = cpu as u64 + 1;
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
    for worker in workers {
        worker
            .join()
            .map_err(|_| "worker thread panicked".to_string())?;
    }
    println!("Controlled workload complete");
    Ok(())
}
