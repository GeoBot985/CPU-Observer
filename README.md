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

Extract `cpuobserver-v1.0.0-windows-x64.zip` and run `cpuobserver.exe` in a Windows terminal. Press `H` for the in-app control summary. `Q`, `Esc`, or Ctrl+C exits; `Space` freezes/resumes the display while capture continues. The release archive contains the executable, this README, the MIT license, and third-party notices.

For development, install the x64 MSVC Rust toolchain and build with:

```powershell
cargo build --workspace --release --target x86_64-pc-windows-msvc
```

Useful commands include `cpuobserver.exe --version`, `cpuobserver.exe --diagnostics`, and `cpuobserver.exe --headless --duration 60 --stats-json`. Headless mode uses the same ETW capture path and prints aggregate results; it does not save the sampled instruction stream.

## Performance and memory

The interface history defaults to 100,000 rows (configurable from 50,000 to 1,000,000). Its live queue holds 8,192 samples; the headless queue holds 262,144. Process/thread identity sets cap at 100,000/500,000 IDs, lifecycle histories and unmatched end records at 100,000/500,000, image mappings and late-identity records at 100,000/262,144, and UI module/decode caches at 8,192/32,768 entries. Caches clear at their limit or stop accepting new records; ETW/UI queue overflow and dropped identity records are counted. Samples may be dropped or remain unknown under pressure, so a full queue never implies a complete trace.

In the CPU-07 matched 60-second capture on a 16-logical-processor Ryzen 9 8945HS, the observer used 1.03 CPU-seconds (about 0.11% of total machine capacity), with peak working set 69,857,280 bytes and peak private bytes 74,113,024 bytes. The machine was saturated by the controlled workload. This is prior-candidate evidence, not a measurement of the final v1.0.0 release; see `evidence/cpu07-matched-performance.json` and the CPU-08 acceptance report for the current release status.

## Known limitations

- Sampling is statistical, not a complete or lossless instruction trace.
- Instruction resolution can fail for inaccessible, dynamically generated, modified, unmapped, or identity-ambiguous code. Unsupported instructions may be shown with decoded assembly and a fallback explanation; undecodable bytes are never presented as a decoded instruction.
- WOW64 mode selection is implemented from PE metadata, but coverage is incomplete and depends on available process and module identity evidence.
- User/kernel classification is an instruction-address heuristic. Kernel module and image availability varies by Windows permissions and image matching.
- CPU-07 native runs disagree materially on attribution/decoding coverage (94.82% decoded in one 20-second controlled run; 10.48% in a separate saturated 60-second matched run, where 801,108 of 915,415 samples lacked process identity). They used different build identifiers and are not directly comparable. CPU-08 records this as unresolved until reproduced with one current build and equivalent populations.
- The repository's existing native terminal screenshot is from an earlier validation build. See `evidence/cpu04-live-ui-owner.png`; it is representative of the interface, not a v1.0.0 acceptance screenshot.

See [docs/LIMITATIONS.md](docs/LIMITATIONS.md), [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md), and [docs/RELEASE_ACCEPTANCE.md](docs/RELEASE_ACCEPTANCE.md) for implementation notes and evidence status. SHA-256 hashes for the release files are in `SHA256SUMS.txt` alongside the executable.

## Representative terminal view

This is an owner-supplied native capture from the earlier CPU-04 validation build. The current release acceptance report identifies the final-build screenshot as incomplete.

![CPU Observer live terminal, earlier validation build](evidence/cpu04-live-ui-owner.png)

## License

CPU Observer is licensed under MIT. Third-party dependency license texts and notices are included in `THIRD_PARTY_NOTICES.txt`.
