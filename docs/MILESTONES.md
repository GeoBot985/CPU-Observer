# CPU Observer milestone status

Test date: 2026-12-04 (Africa/Johannesburg)
Target: Windows 11 Pro x64, build 10.0.26300; AMD Ryzen 9 8945HS with Radeon 780M Graphics; 16 logical processors; stable `x86_64-pc-windows-msvc` Rust toolchain.

## CPU-01 — Native sampling feasibility: PARTIAL / BLOCKED ON ELEVATED VALIDATION

Implemented a Rust ETW kernel logger probe using a real-time ETW event consumer. It requests sampled-profile, process, thread, and image-load system events and has clean-up logic restricted to a session started by this process. It reports diagnostic JSON and records the last headless result.

Evidence:

- Windows target compilation succeeded with `cargo check --target x86_64-pc-windows-msvc`.
- Release compilation succeeded with `cargo build --target x86_64-pc-windows-msvc --release`.
- `cargo clippy --target x86_64-pc-windows-msvc --all-targets --all-features -- -D warnings` succeeded after correction.
- `--diagnostics` identified the correct CPU, OS family, 16 logical processors, and `elevated: false`.
- A five-second genuine ETW start attempt returned Windows error 5 (access denied) at `StartTraceW`; no session was started and no synthetic samples were used.
- The machine-readable output is retained in `evidence/cpu01-last-run.json`; console output is retained in `evidence/cpu01-attempt-console.txt`.

Not yet accepted: multiple-process sampling, user/kernel sample evidence, per-processor distributed workload coverage, validated TID/PID attribution, lifecycle rundown, or session cleanup after a successful run. An elevated rerun is required to continue validation.

## CPU-02 — Machine-code resolution and disassembly: NOT STARTED

Blocked by CPU-01 gate.

## CPU-03 — Explanation engine: NOT STARTED

Blocked by CPU-01 gate.

## CPU-04 — Interactive terminal: NOT STARTED

Blocked by CPU-01 gate.

## CPU-05 — Optimisation and production validation: NOT STARTED

Blocked by earlier milestones.

## Source revision

Initial specification commit: `380a56c docs: establish CPU Observer specification`.

The implementation and this evidence are currently uncommitted. Record the revision again when the CPU-01 changes are committed.

## Elevated ETW retry (2026-12-04)

The release executable was run from a PowerShell window described as elevated, but `--diagnostics` reported `elevated: false`. The subsequent real `StartTraceW` attempt failed with Windows error 1314 (`ERROR_PRIVILEGE_NOT_HELD`). Microsoft documents `SeSystemProfilePrivilege` / “Profile system performance” as required for profiling; a restricted process may require that user right in addition to elevation. No session was started and the attempt should not be described as successful native sampling.

See `evidence/cpu01-last-run.json` for the structured output. The earlier output captured while `StartTraceW` returned access denied is in `evidence/cpu01-attempt-console.txt`.
