# CPU Observer 1.0.0

CPU Observer is a standalone Windows x64 terminal program for observing sampled CPU instruction pointers across the system. It uses Windows Event Tracing for Windows (ETW) `SampledProfile` events, then resolves and decodes instruction bytes when their source can be verified. A deterministic explanation accompanies supported decoded instructions.

The project was created as a small educational tool for seeing how machine instructions, processes, modules, and operating-system activity appear in statistical CPU samples. It is not a debugger or profiler for a single selected process. It does **not** capture every instruction executed by the processor: ETW periodically samples execution, so short-lived instructions and events between samples are not represented.

## What it shows

- System-wide samples from logical processors, including user and kernel instruction addresses when Windows makes them available.
- Process and module attribution using timestamped ETW process/thread/image lifecycle records. Unmatched identities and unresolved instructions are shown as `Unknown` or unresolved instead of guessed.
- x86/x64 instruction decoding and concise semantic explanations for supported operations. Decoding mode is selected from PE image metadata where available, including supported WOW64 images.
- A live terminal display with bounded sample history, freeze/resume, history navigation, display-speed controls, address/module/byte detail toggles, and clean quit controls.

User-mode instruction bytes are read from process memory where accessible, then from an executable image only when its PE identity matches captured ETW metadata. Kernel decoding uses matching image metadata when available. The read is performed after the sample, so it cannot prove that the bytes were unchanged at the instant of sampling.

## Architecture

The Rust application uses a native ETW system logger for sampled-profile and process, thread, and image lifecycle events. Capture feeds a bounded channel. Timestamped lifecycle tracking protects process and thread identity against PID/TID reuse; bounded module mappings and decode caches limit retained state. The terminal UI is built with Ratatui and Crossterm. `iced-x86` decodes x86-family instructions, while a separate Rust module formats deterministic explanations from decoded instruction identifiers and operands. There is no network service, custom kernel driver, emulation, or generated production sample stream.

## Requirements and use

- Windows 11 x64.
- Administrator elevation and the Windows `SeSystemProfilePrivilege` for system-wide ETW capture. Windows displays its normal UAC prompt.
- No Rust installation, Cargo, or network connection is needed to run the release executable.

Extract `cpuobserver-v1.0.0-windows-x64.zip` and run `cpuobserver.exe` in a Windows terminal. Press `H` for the in-app control summary. `Q`, `Esc`, or Ctrl+C exits; `Space` freezes/resumes the display while capture continues. The release archive includes the executable, README, license, third-party notices, release and architecture documentation, aggregate acceptance summaries, and final native screenshot.

For development, install the x64 MSVC Rust toolchain and build with:

```powershell
cargo build --workspace --release --target x86_64-pc-windows-msvc
```

Useful commands include `cpuobserver.exe --version`, `cpuobserver.exe --diagnostics`, and `cpuobserver.exe --headless --duration 60 --stats-json`. Headless mode uses the same ETW capture path and prints aggregate results; it does not save the sampled instruction stream.

## Performance and memory

The interface history defaults to 100,000 rows (configurable from 50,000 to 1,000,000). Its live queue holds 8,192 samples; the headless queue holds 262,144. Process/thread identity sets cap at 100,000/500,000 IDs, lifecycle histories and unmatched end records at 100,000/500,000, image mappings and late-identity records at 100,000/262,144, and UI module/decode caches at 8,192/32,768 entries. Caches clear at their limit or stop accepting new records; ETW/UI queue overflow and dropped identity records are counted. Samples may be dropped or remain unknown under pressure, so a full queue never implies a complete trace.

In the final-build matched 60-second capture on a 16-logical-processor Ryzen 9 8945HS, the observer decoded 913,118 of 950,316 samples (96.086%), with 827,196 of 827,203 samples decoded for the controlled workload process. During the 15-minute churn run, capture-time private memory peaked at 162,422,784 bytes and working set at 131,854,336 bytes. Headless retention is capped at 1.5 million samples; the saturated run counted 12,867,769 retention drops, with zero ETW, real-time buffer, capture queue, image-map, or lifecycle drops. See [CPU-08 acceptance](docs/RELEASE_ACCEPTANCE.md), `evidence/cpu08-native-matched-summary.json`, and `evidence/cpu08-native-stability-summary.json` for details.

## Known limitations

- Sampling is statistical, not a complete or lossless instruction trace.
- Instruction resolution can fail for inaccessible, dynamically generated, modified, unmapped, or identity-ambiguous code. Unsupported instructions may be shown with decoded assembly and a fallback explanation; undecodable bytes are never presented as a decoded instruction.
- WOW64 mode selection is implemented from PE metadata, but coverage is incomplete and depends on available process and module identity evidence.
- User/kernel classification is an instruction-address heuristic. Kernel module and image availability varies by Windows permissions and image matching.
- A small portion of live samples can remain unresolved when identity, module mapping, or instruction bytes are unavailable. The matched final-build test records these counts and leaves them unknown rather than guessing.
- Saturated headless runs can exceed the bounded 1.5-million-sample retention capacity. Retention drops are counted separately from ETW and queue losses.

See [docs/LIMITATIONS.md](docs/LIMITATIONS.md), [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md), and [docs/RELEASE_ACCEPTANCE.md](docs/RELEASE_ACCEPTANCE.md) for implementation notes and evidence status. SHA-256 hashes for the release files are in `SHA256SUMS.txt` alongside the executable.

## Representative terminal view

This is the final v1.0.0 executable running with live native ETW samples. The display columns stay aligned when long process, module, and instruction values are truncated.

![CPU Observer v1.0.0 live terminal](evidence/cpu08-release-terminal.png)

## License

CPU Observer is licensed under MIT. Third-party dependency license texts and notices are included in `THIRD_PARTY_NOTICES.txt`.
