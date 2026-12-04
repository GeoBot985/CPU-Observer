# Architecture status

The intended pipeline remains the specification's Windows ETW capture -> bounded queue -> process/module resolver -> code resolver -> iced-x86 decoder -> deterministic explanations -> bounded history -> Ratatui terminal.

## Implemented in the CPU-01 probe

- Isolated Windows ETW module using `windows-sys`.
- System-wide NT Kernel Logger session for real SampledProfile plus process/thread/image event flags.
- Real-time `OpenTraceW` / `ProcessTrace` consumer on a separate Rust thread.
- Sample count, address-space heuristic, per-CPU histogram, ETW loss counters, and local diagnostics.
- Owned-session cleanup path and explicit existing-session conflict reporting.

## CPU-01 work remaining

- Read-only process/thread/image rundown and lifecycle event decoding.
- Correct sampled TID -> PID/name attribution and process churn handling.
- Controlled workload demonstrating samples from multiple processes and every logical CPU.
- Elevated run proving sample payload layout, user/kernel observations, session cleanup, and event-loss reporting.

The architecture deliberately stops at CPU-01 until native feasibility is demonstrated.
