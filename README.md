# CPU Observer v0.1

CPU Observer is a Windows 11 x64 terminal application for observing genuine ETW sampled CPU instruction pointers. Samples are statistical observations, not a complete instruction trace. It does not emulate execution or create synthetic samples.

## Build

    cargo build --target x86_64-pc-windows-msvc --release

Both shipped applications request standard Windows administrator elevation through an embedded manifest. The capture path explicitly enables and verifies SeSystemProfilePrivilege when the right is available. No Windows security policy is changed.

## Run

    .\target\x86_64-pc-windows-msvc\release\cpuobserver.exe
    .\target\x86_64-pc-windows-msvc\release\cpuobserver.exe --diagnostics
    .\target\x86_64-pc-windows-msvc\release\cpuobserver.exe --headless --duration 60 --stats-json

Headless mode uses the same ETW session as the terminal and writes aggregate results to evidence/cpu01-last-run.json. It does not save sampled instruction streams. --version prints the build identifier.

Display speed is independent of sampling speed. Use `--speed educational`, `very-slow`, `slow`, `normal`, `fast`, `very-fast`, or `maximum`; maximum displays each sample that reaches the terminal history.

The diagnostic probe uses the same shared ETW capture module:

    .\target\x86_64-pc-windows-msvc\release\etw_probe.exe

A controlled workload helper creates one CPU-pinned worker per logical processor. For a production attribution check, start that helper before running the observer:

    $workload = Start-Process -PassThru -RedirectStandardOutput ".\evidence\cpu01-workload.log" -FilePath ".\target\x86_64-pc-windows-msvc\release\cpuobserver_workload.exe" -ArgumentList "70"; $observer = Start-Process -Verb RunAs -Wait -PassThru -FilePath (Resolve-Path ".\target\x86_64-pc-windows-msvc\release\cpuobserver.exe").Path -ArgumentList "--headless --duration 60 --stats-json"; $workload.WaitForExit(); Get-Content ".\evidence\cpu01-workload.log"; Get-Content ".\evidence\cpu01-last-run.json"

The observer may display the standard UAC prompt. The workload does not request elevation. The workload log identifies the known instruction-sequence address; the report includes decoded sample counts grouped by process and module. Run `cpuobserver_workload.exe --version` to check its embedded build identifier without starting a workload.

## Milestones and limitations

See docs/MILESTONES.md, docs/ARCHITECTURE.md, and docs/LIMITATIONS.md. Native feasibility evidence from the physical machine was supplied by the project owner and is identified as such.

## Release archive

The Windows x64 v0.1 archive is `dist/cpuobserver-v0.1.0-windows-x64.zip`. It contains the application, diagnostic probe, controlled workload helper, source manifest, lockfile, README, specification, validation status documents, and dependency notice/licence texts. SHA-256 digests for the archive and executables are recorded in `evidence/cpu06-release.json`. The archive's production executables embed the standard `requireAdministrator` manifest. Consult the milestone report for requirements that remain partial or untested; packaging does not imply those checks passed.
