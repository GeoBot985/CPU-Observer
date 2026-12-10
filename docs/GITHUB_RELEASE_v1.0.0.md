# CPU Observer v1.0.0 — Initial Stable Release

CPU Observer is a standalone Windows terminal application for system-wide statistical CPU instruction-pointer sampling. It reads Windows ETW `SampledProfile` events, resolves process and module attribution where supported, decodes available x86/x64 instructions, and displays deterministic explanations for supported operations.

## Requirements and installation

- Windows 11 x64.
- Administrator elevation and `SeSystemProfilePrivilege` for system-wide ETW capture. Windows presents the standard UAC prompt. No kernel driver is installed.
- Download and extract `cpuobserver-v1.0.0-windows-x64.zip`, then run `cpuobserver.exe` from an elevated Windows Terminal or PowerShell window.
- Press `H` in the application for keyboard help. Rust and network access are not required to run the release executable.

## Verified results

- Matched native capture decoded 913,118 of 950,316 samples (96.086%); the controlled workload decoded 827,196 of 827,203 (99.99915%).
- A 15-minute native churn capture received 14,367,769 samples. Reported ETW, real-time buffer, capture queue, image-map, and lifecycle loss counters were zero.
- Native keyboard, resize, terminal restoration, normal exit, Ctrl+C, and ETW session cleanup checks passed.
- Automated debug and release suites each passed 41 tests; formatting, strict Clippy, and Windows x64 release build passed locally. Hosted CI reports ordinary build/test checks and does not claim elevated native ETW acceptance.
- The accepted executable was built from source commit `0bce348ea3cbb74b08b8f9628da462b2e4829cbe`; `v1.0.0` remains attached to the accepted closure commit.

CPU Observer samples periodically; it does not trace every executed instruction. Decoding percentages describe only these measured sample populations. The headless retention cap was reached in the saturated 15-minute run, producing 12,867,769 counted retention drops. An elevated-child wrapper exit-code readback was unavailable after completion, while workload completion and ETW shutdown were recorded.

## Verify the downloaded archive

The release includes `cpuobserver-v1.0.0-windows-x64.zip.sha256`. In PowerShell, compare the result with the accepted SHA-256 below:

```powershell
Get-FileHash .\cpuobserver-v1.0.0-windows-x64.zip -Algorithm SHA256
```

```text
2cd6668c1e6263eb2e22d4cb41f942117de0dcdd3137876683b488b46ee7afd7
```

The accepted executable and archive are the original CPU-08 artifacts; the executable was not rebuilt for this publication.
