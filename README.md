# CPU Observer v0.1

CPU Observer is a Windows 11 x64 Rust terminal application for observing real ETW sampled CPU instruction pointers. Samples are statistical observations, not a complete instruction trace. The application does not emulate execution or generate sample data.

## Current status

Only the CPU-01 native sampling feasibility probe is implemented. The probe starts the NT Kernel Logger ETW session, enables sampled profile and process/thread/image events, consumes real-time event records, reports loss counters, and stops only the session it created. Decoding, explanations, process/module rundown, and the interactive terminal are intentionally gated on successful native sampling validation.

## Build

```powershell
cargo build --release
```

## Run

System-wide kernel profiling requires an elevated PowerShell or Windows Terminal. Start it with **Run as administrator**, then:

```powershell
.\target\release\cpuobserver.exe --diagnostics
.\target\release\cpuobserver.exe --headless --duration 60 --stats-json
```

`--diagnostics` is read-only and does not create an ETW session. Headless validation uses real Windows ETW; it never substitutes fixture or generated samples. `--stats-json` prints the report and writes `evidence/cpu01-last-run.json`. If another component owns the NT Kernel Logger, CPU Observer reports the conflict and leaves that session untouched.

## Current known limitations

- Run on the target hardware has not yet been possible because the current process token is not elevated. The actual `StartTraceW` call returned Windows error 5 (access denied).
- Process/thread/image rundown and sampled-TID-to-PID attribution are not complete.
- The probe currently does not prove collection across all 16 logical processors or multiple processes.
- No machine-code resolution, instruction decoding, explanation engine, or interactive TUI is implemented yet.
- CPU Observer is therefore a feasibility prototype, not a usable instruction viewer.
