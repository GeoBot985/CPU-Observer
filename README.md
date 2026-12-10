# CPU Observer

![CPU Observer logo](assets/cpu-observer-logo.svg)

**System-wide statistical CPU instruction sampling for Windows, written in Rust.**

[![Release](https://img.shields.io/github/v/release/GeoBot985/CPU-Observer?display_name=tag&label=release)](https://github.com/GeoBot985/CPU-Observer/releases/latest)
[![Platform](https://img.shields.io/badge/platform-Windows%2011%20x64-2563eb)](#requirements)
[![Language](https://img.shields.io/badge/language-Rust-dea584)](https://www.rust-lang.org/)
[![License: MIT](https://img.shields.io/badge/license-MIT-64748b.svg)](LICENSE)
[![CI](https://github.com/GeoBot985/CPU-Observer/actions/workflows/ci.yml/badge.svg)](https://github.com/GeoBot985/CPU-Observer/actions/workflows/ci.yml)

[Download CPU Observer v1.0.0 for Windows x64](https://github.com/GeoBot985/CPU-Observer/releases/latest/download/cpuobserver-v1.0.0-windows-x64.zip) · [Release notes](https://github.com/GeoBot985/CPU-Observer/releases/tag/v1.0.0)

![CPU Observer — live sampling, disassembly and explanation](assets/cpu-observer-header.svg)

![CPU Observer running in a Windows terminal; process names, thread IDs, and process IDs are masked for publication](evidence/cpu08-release-terminal.png)

CPU Observer makes sampled processor activity inspectable in a live terminal. It consumes Windows ETW `SampledProfile` events, attributes instruction pointers to processes and modules where the evidence supports it, decodes available x86/x64 bytes, and explains supported instructions. It is a compact systems-programming project about joining high-rate operating-system events with process identity, executable images, instruction decoding, and a bounded interactive display.

> **Sampling, not tracing:** the processor is sampled periodically. CPU Observer does not observe every instruction or reconstruct a complete execution trace. Decoding percentages below apply only to the measured sample populations; they are not accuracy claims for all processor activity.

## Motivation and engineering goals

The project explores how far a standalone user-mode Windows program can go in turning system-wide statistical instruction-pointer samples into useful, inspectable information. The implementation aims to keep collection and presentation decoupled, bound retained state, validate executable identity before disk-based byte reconstruction, and report uncertainty instead of inventing process or instruction details.

## Capabilities

- Collects system-wide `SampledProfile` events through a native Windows ETW system logger.
- Tracks process/thread lifecycle and image records to improve attribution across PID/TID reuse.
- Reads user-process memory when permitted; falls back to an executable image only after PE identity checks.
- Decodes x86/x64 instructions with `iced-x86` and supplies deterministic explanations for supported instruction families.
- Shows user/kernel address classification, process/module, thread, address, assembly, and explanation in a terminal UI.
- Uses bounded channels, sample history, mappings, and caches, with separate loss and retention counters.
- Supports headless aggregate diagnostics and clean ETW session shutdown.

## Install and run

### Requirements

- Windows 11 x64 and an x64 terminal.
- Administrator elevation and `SeSystemProfilePrivilege` for system-wide ETW profiling. Windows presents its standard UAC prompt. Elevation is needed because the application starts a system logger and enables the Windows profiling privilege; it does not install a driver.
- The downloaded executable is self-contained; Rust, Cargo, and network access are not required at runtime.

Download and extract the [Windows x64 release ZIP](https://github.com/GeoBot985/CPU-Observer/releases/latest/download/cpuobserver-v1.0.0-windows-x64.zip), then run `cpuobserver.exe` from an elevated PowerShell or Windows Terminal. Use `H` inside the application for its built-in controls.

### Command-line options

The application supports:

```text
cpuobserver.exe --version
cpuobserver.exe --help
cpuobserver.exe --diagnostics
cpuobserver.exe --headless --duration 60 --stats-json
cpuobserver.exe --speed fast --history 100000 --no-color
```

`--headless` captures aggregate statistics without opening the terminal interface. `--duration` sets the capture time in seconds. `--stats-json` writes aggregate statistics as JSON (including a local evidence file). `--diagnostics` prints host and token diagnostics; review that output before sharing it. `--speed` accepts `educational`, `very-slow`, `slow`, `normal`, `fast`, `very-fast`, or `maximum`. `--history` sets terminal history between 50,000 and 1,000,000 rows. `--no-color` disables color. Headless mode does not save a sampled instruction stream.

### Keyboard controls

| Key | Action |
|---|---|
| `H` | Show or hide help |
| `Space` | Freeze or resume the display; capture continues |
| `E`, `C`, `A`, `M`, `D` | Toggle explanation, color, address, module, and detail displays |
| `+`, `-` | Increase or decrease display speed |
| Arrow keys, `Page Up`, `Page Down`, `Home`, `End` | Navigate sample history |
| `Q`, `Esc`, `Ctrl+C` | Exit |

## Architecture

```mermaid
flowchart LR
    ETW[Windows ETW SampledProfile + lifecycle/image events]
    Ingest[ETW callback and sample ingestion]
    Queue[Bounded sample channel]
    Life[Process/thread lifecycle attribution]
    Module[Timestamped process/module and kernel image resolution]
    Resolve[Read-only process memory or identity-matched PE bytes]
    Decode[iced-x86 instruction decoder]
    Explain[Deterministic semantic explanation]
    Cache[Bounded mappings, caches, and sample history]
    UI[Ratatui terminal presentation]
    ETW --> Ingest --> Queue --> Life --> Module --> Resolve --> Decode --> Explain --> Cache --> UI
```

See [the architecture notes](docs/ARCHITECTURE.md) for details on attribution, byte provenance, bounded state, and tradeoffs.

## Validation results

Final native acceptance used the packaged executable whose SHA-256 is recorded in [`evidence/cpu08-artifacts.json`](evidence/cpu08-artifacts.json). The detailed report is [`docs/RELEASE_ACCEPTANCE.md`](docs/RELEASE_ACCEPTANCE.md).

| Measurement | Accepted result |
|---|---:|
| Overall decoded samples in matched capture | 913,118 / 950,316 (96.086%) |
| Controlled workload decoded samples | 827,196 / 827,203 (99.99915%) |
| Native stability capture | 15 minutes; 14,367,769 samples |
| ETW, buffer, capture queue, image, and lifecycle loss counters | 0 reported in these runs |
| Debug and release automated test suites | 41 library tests each |
| Native keyboard, resize, terminal restoration, and normal/Ctrl+C exit | PASS |
| Distribution extraction and checksum verification | PASS |

These are measurements of those runs and sample populations, not guarantees of universal coverage. In the saturated stability run, the bounded 1.5-million sample headless retention limit was reached, producing 12,867,769 counted retention drops. The elevated-child wrapper did not expose an exit-code readback after completion; workload completion and ETW shutdown were independently recorded. Hosted CI runs ordinary build and test checks; it does not claim elevated native ETW acceptance.

## Build from source

Install the stable Rust MSVC toolchain and Windows SDK components for the `x86_64-pc-windows-msvc` target, then run:

```powershell
cargo fmt -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo test --locked --release
cargo build --locked --release --target x86_64-pc-windows-msvc
```

The release profile statically links the MSVC CRT for the Windows target. See [CI](.github/workflows/ci.yml) for the hosted checks.

## Known limitations

- ETW sampling is statistical and cannot provide a complete instruction trace.
- Process/thread identity and module labels depend on available lifecycle events and snapshots; ambiguous records remain unknown.
- Process memory can be inaccessible or already changed after a sample. JIT, modified, or mismatched images may remain unresolved.
- Kernel addresses can be attributed to modules, but kernel instruction bytes are not currently reconstructed.
- WOW64 mode selection is implemented from PE metadata, but broad 32-bit runtime coverage is not certified.
- User/kernel classification uses an address heuristic.
- Bounded caches and history can drop or decline records under sustained pressure.

Details are in [Known limitations](docs/LIMITATIONS.md).

## Project status and acknowledgements

CPU Observer is feature-complete at v1.0.0. Development is closed; maintenance is best-effort. The project is licensed under MIT. Third-party crate license texts and notices are included in [`THIRD_PARTY_NOTICES.txt`](THIRD_PARTY_NOTICES.txt). The decoder uses [`iced-x86`](https://github.com/icedland/iced), the terminal uses [Ratatui](https://github.com/ratatui/ratatui) and [Crossterm](https://github.com/crossterm-rs/crossterm), and Windows APIs are accessed through [`windows-rs`](https://github.com/microsoft/windows-rs).
