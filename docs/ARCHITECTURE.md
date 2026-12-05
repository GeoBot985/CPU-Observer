# Architecture status

Current pipeline:

Windows ETW -> bounded sample channel -> process/thread attribution -> process/module map -> read-only code resolver -> iced-x86 decoder -> deterministic explanation -> bounded history -> Ratatui terminal.

## Shared capture

The production executable and diagnostic probe use the same Windows ETW capture module. It reads the current process token, enables SeSystemProfilePrivilege when needed, verifies the resulting privilege state from a fresh TokenPrivileges query, creates a unique session GUID through CoCreateGuid and a per-capture logger name, starts the custom real-time system logger session, consumes SampledProfile events, reports ETW loss counters, and stops only the session it created. The interval remains at the Windows default.

The ETW callback extracts the sampled instruction pointer, payload thread ID, ETW timestamp, and logical processor. A Toolhelp thread snapshot refreshes TID-to-PID attribution twice per second; a live thread query is used as a fallback. Unknown PIDs remain zero and are counted. Observations use try_send into a bounded channel, counting channel-full drops.

## Resolution, decode, and presentation

For nonzero PIDs, code resolution reads up to 15 bytes at the sampled address with read-only OpenProcess/ReadProcessMemory access. Unavailable bytes remain unresolved. Toolhelp module snapshots provide process module names and loaded address ranges for display, refreshed every five seconds. If live reads fail within a known module, the resolver maps the RVA to a PE section only after matching the disk image's machine, timestamp, and image size to the process's mapped headers. Byte provenance distinguishes live memory from a matching image. PE metadata supplies x86/x64 decoder mode; `IsWow64Process` provides a process-level fallback. PSAPI supplies loaded kernel-driver names and bases for module attribution; kernel instruction bytes remain unresolved because the live kernel image cannot currently be identity-verified. The TUI caches code by PID/address and process names by PID, retains a configurable bounded history, and consumes the stream separately from ETW collection.

The decoder constructs explanations from decoded mnemonic and operand data for common instruction families. Unsupported semantics use a deterministic fallback that still displays the decoded assembly.

Headless statistics aggregate decoded samples by process and module, report explanation coverage, and measure the observer process's CPU time, working set, peak working set, and private bytes over capture plus decoding. These are per-run measurements; they do not replace comparison runs for estimating system-wide monitoring overhead.

## Known architectural gaps

- ETW process/thread/image lifecycle events are not decoded. Snapshot refresh bounds but does not eliminate TID/PID reuse ambiguity.
- PE matching checks machine, timestamp, and image size, but module identity and lifecycle are not tied to ETW rundown.
- Kernel module name/range attribution is implemented through PSAPI; kernel image byte reconstruction remains unsupported. WOW64 mode selection is implemented but needs native validation against a 32-bit process.
- The TUI's native end-to-end behavior and resource impact have not been measured.

## CPU-06 review notes

Resolution results identify whether bytes came from live process memory or an identity-checked PE on disk. Image reconstruction checks machine, timestamp, image size, and checksum where captured metadata is available; when it is not available, remote PE headers must match the disk image before reconstruction. Unmapped, inaccessible, or mismatched images remain unresolved. A sampled PID is not a process creation identity: process names are refreshed periodically and TID-to-PID mapping uses snapshots, so reuse can briefly misattribute samples. Module snapshots and decode caches are time/capacity bounded but do not form a lifecycle-complete mapping. History, sample queues, image mappings, and code caches have fixed bounds. The interactive shutdown path restores raw mode/alternate screen on ordinary return and requests capture stop before joining its thread; Ctrl+C restoration and ETW cleanup have not been verified in native terminal interaction.
