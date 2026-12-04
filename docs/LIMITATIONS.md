# Limitations

This is not yet a production instruction observer. CPU-01 implementation is partial and not validated against real sample events on the target Windows host.

The current execution token is not elevated. On 2026-12-04, a five-second real ETW attempt failed in `StartTraceW` with Windows error 5 (access denied), before creating a session or receiving samples. See `evidence/cpu01-last-run.json`.

The capture callback's kernel/user split is an address-range heuristic. Process and thread lifecycle maps are not implemented, so header PID must not be interpreted as verified sampled-process attribution. Per-CPU coverage has not yet been tested under controlled distributed load. No sampled instructions are saved to disk; only aggregate diagnostic evidence is saved by explicit `--stats-json`.
