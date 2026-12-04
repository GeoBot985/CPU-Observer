use cpuobserver::capture;
use std::{sync::mpsc, time::Duration};

fn main() {
    if let Err(error) = run() {
        eprintln!("FAIL {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let executable = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
    println!("Executable: {}", executable.display());
    println!("Build timestamp (unix): {}", env!("ETW_PROBE_BUILD_TIME"));
    println!("Build ID: {}", env!("ETW_PROBE_BUILD_ID"));
    println!("PID: {}", std::process::id());
    println!("Token before capture: {}", capture::token_report());

    let (sender, receiver) = mpsc::sync_channel(65_536);
    let stats = capture::run_with_samples(Duration::from_secs(10), Some(sender))?;
    println!("Token after capture: {}", capture::token_report());
    let samples: Vec<_> = receiver.try_iter().collect();
    println!("First sampled instruction pointers:");
    for sample in samples.iter().take(20) {
        println!(
            "  0x{:016X} TID={} PID={} CPU={}",
            sample.instruction_pointer,
            sample.thread_id,
            sample.process_id,
            sample.logical_processor
        );
    }
    println!("Total samples captured: {}", stats.samples_received);
    println!(
        "ETW statistics: {}",
        serde_json::to_string_pretty(&stats).map_err(|e| e.to_string())?
    );
    Ok(())
}
