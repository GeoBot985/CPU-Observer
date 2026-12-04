mod capture;
mod ui;

use std::{env, time::Duration};

fn main() {
    if let Err(error) = run() {
        eprintln!("cpuobserver: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        println!(
            "CPU Observer v0.1\n\nUsage: cpuobserver [--headless] [--duration SECONDS] [--stats-json] [--diagnostics]\n\nCPU-01 feasibility build: real Windows ETW SampledProfile events only."
        );
        return Ok(());
    }
    if args.iter().any(|arg| arg == "--diagnostics") {
        #[cfg(windows)]
        {
            println!("{}", serde_json::to_string_pretty(&capture::diagnostics())?);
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
        return Err("CPU-01 currently provides the native headless feasibility probe; interactive UI follows after the sampling gate".into());
    }
    #[cfg(windows)]
    {
        match capture::run(Duration::from_secs(duration)) {
            Ok(stats) => {
                let json = serde_json::to_string_pretty(&stats)?;
                if args.iter().any(|arg| arg == "--stats-json") {
                    std::fs::create_dir_all("evidence")?;
                    std::fs::write("evidence/cpu01-last-run.json", &json)?;
                }
                println!("{json}");
            }
            Err(error) => {
                let failure = serde_json::json!({"status":"failed_to_start", "error":error, "diagnostics":capture::diagnostics()});
                let json = serde_json::to_string_pretty(&failure)?;
                if args.iter().any(|arg| arg == "--stats-json") {
                    std::fs::create_dir_all("evidence")?;
                    std::fs::write("evidence/cpu01-last-run.json", &json)?;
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

fn arg_value<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter()
        .position(|arg| arg == name)
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
}
