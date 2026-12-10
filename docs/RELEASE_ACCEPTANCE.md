# CPU Observer v1.0.0 — CPU-08 acceptance report

**Candidate disposition: PARTIAL — do not tag `v1.0.0` yet.** The quality gates and x64 package are ready, but current-build native ETW, 15-minute churn stability, and final-build terminal interaction have not been accepted. The prior attribution measurements also remain incomparable. Keep the executable as a candidate until those checks are completed.

## Source and package

- Tested source revision: `50da6136489a09f4018ebc314cc753a65f6d0c36`.
- Release: `dist/cpuobserver.exe`, Windows x64 PE (`IMAGE_FILE_MACHINE_AMD64`).
- SHA-256: `8fef5c0f0003bef5f19935dc1844514b33c354ecb79addb8b5c6f03ec83f9847`.
- The executable is linked with the static MSVC CRT. PE imports are Windows system libraries; it does not require Rust, Cargo, or a separately installed Visual C++ runtime.
- Archive: `dist/cpuobserver-v1.0.0-windows-x64.zip` (candidate package; contents include the executable, README, MIT license, third-party notices, technical notes, and the earlier representative terminal image).
- The current release exe checksum was computed from the packaged file and matched the release build output. The ZIP SHA-256 is recorded in `evidence/cpu08-artifacts.json`.

## Acceptance status

| Requirement | Status | Evidence / remaining work |
|---|---|---|
| CPU-08A — recover baseline | PASS | Baseline HEAD was `9e9067143729b5aedbbc27f649eedb4e515dc212`, with CPU-07 source/evidence changes uncommitted. The pre-change workspace suite passed 38 tests. Existing v0.1 package and CPU-07 native evidence were inventoried and preserved. |
| CPU-08B — identity, attribution, decoding | PARTIAL | Lifecycle generation, PID/TID reuse, stale module lifetime, PE identity, decoder provenance, and unknown fallback have regression coverage. CPU-07's 20.58-second run reported 306,030/322,738 decoded (94.82%), zero ETW/queue losses, and a clean stop. A separate 60-second saturated matched run reported 95,958/915,415 decoded (10.48%), including 801,108 missing-process-identity failures. They carry different build identifiers (`11908-…-0.1.0` and `16084-…-0.1.0`) and workload populations. The later run suggests improvement but does not prove the discrepancy is resolved. Re-run matched populations with this v1.0.0 build. |
| CPU-08C — bounded memory and 15-minute stability | PARTIAL | Unbounded UI identity/module caches, distinct PID/TID sets, and pending lifecycle-end records were found and bounded. Limits and retained cache counts are reported, and tests exercise identity and pending-end caps. Limits: UI history 100,000 default (50,000–1,000,000), UI/headless queues 8,192/262,144, PID/TID sets 100,000/500,000, lifecycle histories and pending ends 100,000/500,000, image mappings/late identities 100,000/262,144, UI module/code caches 8,192/32,768. A native 15-minute sampling and process/module churn measurement has not been run on this build. |
| CPU-08D — native terminal | NOT TESTED | The current executable requires administrator elevation. The session is medium-integrity; Computer Use instructions prohibit acting on Windows security prompts. No UAC approval was provided, so final-build live display, keyboard controls, pause/resume, resize, normal exit, Ctrl+C, terminal restoration, and ETW cleanup from the TUI are not claimed. Unit tests cover control parsing and layout only. `evidence/cpu04-live-ui-owner.png` is a real but earlier-build screenshot; it is not final-build acceptance evidence. |
| CPU-08E — production build and package | PARTIAL | All requested automated gates passed on the tested source revision. The optimized x64 MSVC executable and ZIP were produced; architecture, static CRT linkage, and release checksum were inspected. The package has not been launched outside the development directory; an actual elevated ETW capture, cancellation/insufficient-privilege behavior, and current-build session cleanup remain NOT TESTED. |
| CPU-08F — portfolio documentation | PARTIAL | README explains sampling, architecture, usage, measured historical performance, bounded retention, and known limits without implying complete instruction tracing. A representative native screenshot is included, clearly labeled as an earlier build; a v1.0.0 screenshot remains outstanding. |
| CPU-08G — commit and closure | PARTIAL | Candidate source and CPU-07/CPU-08 evidence are committed; the acceptance report is committed separately. Working tree is clean. The v1.0.0 tag is withheld until material native checks and the attribution comparison are closed. |

## Automated quality gates

All ran successfully on source revision `50da6136489a09f4018ebc314cc753a65f6d0c36`:

- `cargo fmt --all -- --check` — PASS.
- `cargo clippy --workspace --all-targets -- -D warnings` — PASS.
- `cargo test --workspace` — PASS, 40 tests.
- `cargo test --workspace --release` — PASS, 40 tests.
- `cargo build --workspace --release` — PASS.
- `cargo build --workspace --release --target x86_64-pc-windows-msvc` — PASS.
- Project-specific tests in the workspace cover x86/x64 PE selection, lifecycle reuse, image identity/lifetime, truthful decoding, UI controls/layout, and cap behavior. Native `cpu01r.ps1` / `cpu04-interactive.ps1` acceptance scripts were not run on this build because they need the elevated native session.

## Native performance evidence (prior candidate only)

The CPU-07 matched 60-second test on a 16-logical-processor Ryzen 9 8945HS recorded 1.03125 observer CPU-seconds (about 0.11% of total machine capacity), 69,857,280-byte peak working set, and 74,113,024-byte peak private memory. The system was at 100% utilization in both enabled and disabled series; the controlled workload recorded 835.48 CPU-seconds without the observer and 780.30 with it. This saturated prior-build measurement is not a v1.0.0 overhead claim. Its capture recorded 915,415 samples, zero ETW/buffer/queue loss, and clean ETW stop, but only 10.48% decoded.

No current-release 15-minute series exists. CPU, working set, private bytes, retained cache counts, and loss totals for such a run are therefore NOT TESTED.

## Third-party licensing

`cargo-about` scanned 75 resolved crates for the locked Windows x64 dependency graph (`evidence/cpu08-licenses.json`). `THIRD_PARTY_NOTICES.txt` contains the dependency table and detected license texts; the application license is MIT in `LICENSE`. The production executable statically links the MSVC runtime, so no separate runtime binary is distributed.

## Remaining closure conditions

1. Approve the app's normal UAC prompt once so the test harness can run the final candidate elevated.
2. Run one approximately 15-minute current-build ETW stability/workload-churn test and record memory/cache/loss metrics.
3. Run a matched current-build attribution comparison with equivalent sample populations.
4. Exercise the actual packaged TUI's keys, resize, normal/Ctrl+C exit, restoration, and ETW stop, and capture a v1.0.0 representative screenshot.
5. Launch the packaged executable from outside the repository and verify checksum, insufficient-privilege behavior, actual capture, and cleanup; refresh ZIP and evidence hashes after the final screenshot/report changes.

Until these items are closed, this repository remains a release candidate and must not be tagged as accepted v1.0.0.
