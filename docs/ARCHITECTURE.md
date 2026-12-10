# Architecture

CPU Observer is a single Windows user-mode Rust application. The implementation flow is:

```mermaid
flowchart LR
    ETW[Windows system logger: sampled profile and process/thread/image events]
    Callback[ETW callback extracts IP, TID, timestamp, processor]
    Channel[Bounded sample channel]
    Identity[TID/PID snapshots and lifecycle history]
    Images[Process module snapshots and PSAPI kernel modules]
    Bytes[Read-only process memory; identity-checked PE fallback]
    Decoder[iced-x86 decoder, PE-selected bitness]
    Explanation[Deterministic instruction/operand explanations]
    State[Bounded history, mapping and decode caches]
    Terminal[Ratatui / Crossterm terminal]
    ETW --> Callback --> Channel --> Identity --> Images --> Bytes --> Decoder --> Explanation --> State --> Terminal
```

## Collection and attribution

The Windows capture module enables `SeSystemProfilePrivilege` when required, verifies the privilege state, creates a uniquely named system logger session, and consumes `SampledProfile` events. The callback extracts the sampled instruction pointer, payload thread ID, ETW timestamp, and logical processor, then uses nonblocking insertion into a bounded channel. Event, real-time buffer, queue, lifecycle, and image-map drops are counted. Shutdown stops only the logger session created for that capture.

Process and thread lifecycle records are maintained with bounded histories. A Toolhelp thread snapshot refreshes TID-to-PID attribution periodically, with a live query fallback. This reduces PID/TID reuse errors but cannot eliminate ambiguity if a sample races with lifecycle changes or a record is unavailable. The application leaves unmatched identities unknown rather than guessing.

Process module snapshots provide loaded ranges and names. Kernel module names and bases are obtained through PSAPI. These mappings are periodically refreshed snapshots, not a complete lifecycle-ordered address-space trace.

## Instruction bytes and decoding

For a nonzero PID, the resolver attempts read-only `OpenProcess` and `ReadProcessMemory` access at the sampled address. If live reading fails within a known module, the resolver may use bytes from a disk PE image after matching its machine, timestamp, and image size to mapped headers. The recorded provenance distinguishes live memory from a matching image. Memory read occurs after sampling, so code may have changed since the sampled instruction pointer was recorded.

PE metadata selects x86 or x64 decoding mode; process WOW64 status is a fallback. `iced-x86` decodes available instruction bytes. A separate Rust explanation layer maps supported mnemonic and operand forms to deterministic descriptions. Other valid instructions retain their decoded assembly with a fallback explanation. Missing or invalid bytes stay unresolved. Kernel module attribution is supported, while kernel instruction-byte reconstruction is not currently implemented.

## Bounded state and display

ETW capture sends samples through a bounded channel so a slow display does not block the callback. The interface retains a bounded history, with configurable capacity. PID/TID state, lifecycle histories, module maps, late identity records, and UI caches have explicit limits; overflow or saturation is counted where applicable. Headless collection has a separate bounded queue and sample-retention cap. Reaching a retention limit means samples are omitted from retained results, not that ETW failed to deliver them.

The terminal consumes capture data separately from the ETW callback. It displays CPU, process, module, TID/PID, address, decoded assembly, and explanation fields. Long text is truncated to terminal display width so subsequent columns remain aligned. Keyboard navigation affects the view while collection continues.

## Engineering tradeoffs

- **PID/TID reuse:** timestamped lifecycle data and refreshed snapshots provide bounded attribution context; gaps and races remain possible.
- **Stale mappings:** snapshots refresh periodically, so mapping changes can briefly lag. Unverified addresses are not assigned a confident module.
- **Ambiguous attribution:** unknown is a valid result. The program avoids silently assigning a sample based only on a stale numeric identifier.
- **WOW64:** PE metadata and `IsWow64Process` select decoder mode, but acceptance does not certify broad 32-bit workload coverage.
- **Bounded retention:** fixed-capacity queues and caches limit memory growth. Under load, the application counts losses or drops retained samples rather than growing without bound.
- **ETW cleanup:** capture owns a unique logger session and stops that session on normal shutdown. Native acceptance exercised normal quit and Ctrl+C restoration and verified that the CPU Observer session was absent after exit.

## Scope boundaries

CPU Observer is a statistical sampler, not a complete instruction tracer, debugger, hypervisor, custom kernel driver, or process-specific profiler. It does not persist the sampled instruction stream. The percentages in the acceptance report describe only the corresponding measured sample populations.
