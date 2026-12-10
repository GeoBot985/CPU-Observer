# CPU Observer v1.0.0 — CPU-08 acceptance report

**Disposition: ACCEPTED. The `v1.0.0` release is tagged and development is closed.** Final native acceptance used the packaged Windows x64 executable whose SHA-256 is `281c729c636cc753f3ff0d7396083e4b0b57c9d1c131f3ec9b7230791f099def` (build `3364-1796908634051256500-1.0.0`). The source commit containing the application fix is `0bce348ea3cbb74b08b8f9628da462b2e4829cbe`.

## Release candidate and package

- Executable: `dist/cpuobserver.exe`, Windows x64 / AMD64, static MSVC CRT.
- Executable SHA-256: `281c729c636cc753f3ff0d7396083e4b0b57c9d1c131f3ec9b7230791f099def`.
- Archive: `dist/cpuobserver-v1.0.0-windows-x64.zip`; its final SHA-256 is listed in `evidence/cpu08-artifacts.json` and `dist/SHA256SUMS.txt`.
- Package verification: the executable extracted from the release ZIP has the same SHA-256 as `dist/cpuobserver.exe`. The package includes the README, MIT license, third-party notices, architecture and limitation notes, this report, native acceptance summaries, and the final terminal screenshot.
- Test machine: AMD Ryzen 9 8945HS with Radeon 780M Graphics, Windows 11 x64, 16 logical processors.

## Acceptance results

| Requirement | Result | Evidence |
|---|---|---|
| CPU-08A — recover and baseline the project | PASS | Baseline history and earlier CPU-07 evidence were preserved in the repository. |
| CPU-08B — matched attribution and decoding | PASS | `evidence/cpu08-native-matched-summary.json`. The packaged build captured 950,316 samples in 60.35 seconds; 913,118 decoded (96.086%). User-mode coverage was 96.007%; kernel-mode coverage was 99.716%. The controlled workload decoded 827,196 of 827,203 samples (99.999%). Seven short-lived workload processes ran. All 16 logical processors were observed; ETW, real-time buffers, capture queue, image mappings, and process/thread lifecycle counters reported zero loss. ETW shutdown returned 0. |
| CPU-08C — memory and 15-minute churn stability | PASS | `evidence/cpu08-native-stability-summary.json` and the resource series in `evidence/cpu08-native-stability-series.jsonl`. Capture duration was 900.224 seconds; 14,367,769 samples were received at about 15,960/s across all 16 CPUs, with 75 short-lived child processes. There were zero ETW event, real-time buffer, capture queue, image-map, or lifecycle drops. The bounded headless history retained 1.5 million samples and counted 12,867,769 retention drops. During capture, private memory peaked at 162,422,784 bytes and working set at 131,854,336 bytes; the post-capture decoding report peaked at 167,288,832 bytes working set. Cache counts remained below configured limits. ETW shutdown returned 0. |
| CPU-08D — native terminal controls, resize, restoration, screenshot | PASS | `evidence/cpu08-ui-summary.json` and `evidence/cpu08-release-terminal.png`. The final executable responded to help, freeze/resume, explanation/color/address/module/detail toggles, speed, history navigation, and quit. The console changed from 120×50 to 99×41 and returned to 120×50. Both normal `Q` and Ctrl+C ended the app, restored input/output modes, and left no CPU Observer ETW session active. |
| CPU-08E — release build and distribution | PASS | Optimized Windows x64 build and ZIP were checked. The extracted ZIP executable hash matches the release executable; `SHA256SUMS.txt` lists package file hashes. |
| CPU-08F — release documentation | PASS | README, limitation notes, acceptance evidence, and final native screenshot are included in the release package. |
| CPU-08G — commit and closure | PASS | The application alignment fix and final acceptance evidence are committed. The `v1.0.0` tag points to the closure commit. No development work remains open. |

## Display defect found and corrected

The user’s final screenshot showed process, module, and instruction fields shifting when values exceeded their format widths. Those widths were minimums, so long text moved every later field. The TUI now truncates by terminal display width, adds an ellipsis, and pads each cell to its fixed width. The helper accounts for double-width Unicode characters. Regression coverage verifies the fixed widths.

## Quality gates

All passed on the final application source:

- `cargo fmt -- --check`
- `cargo clippy --locked --all-targets -- -D warnings`
- `cargo test --locked --lib` — 41 passed
- `cargo build --release --locked --target x86_64-pc-windows-msvc`

## Non-critical limitations

- ETW sampling is statistical; it is not a complete instruction trace.
- Under the 15-minute saturated workload, the bounded headless retention cap discarded 12,867,769 samples after reaching 1.5 million retained samples. ETW, buffer, queue, and lifecycle loss counters remained zero. Use the matched 60-second measurement for decoding coverage; the stability run primarily validates memory bounds and churn behavior.
- In the matched capture, samples that lacked safe process identity, mapped module bytes, or readable memory remained unresolved. No identity or instruction bytes are guessed.
- User/kernel classification uses an address heuristic. Runtime-patched or dynamic code, inaccessible memory, and broad WOW64 coverage can remain unresolved or incomplete.
- The PowerShell capture wrapper did not expose exit-code values for its elevated child process objects. Both waits returned; the workload log recorded completion; the raw report recorded a zero ETW shutdown result. This affects wrapper bookkeeping only, not the captured results or ETW cleanup.

The final package and evidence were verified on 2026-12-10. CPU Observer v1.0.0 is accepted; development is concluded.
