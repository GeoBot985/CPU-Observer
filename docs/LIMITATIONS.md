# Known limitations

- **Sampling:** ETW periodically samples instruction pointers. CPU Observer does not capture every instruction or provide a complete execution trace.
- **Identity:** Process, thread, and module labels depend on timestamped lifecycle records and captured image metadata. Samples that cannot be matched safely remain `Unknown`.
- **Instruction bytes:** Live memory may be inaccessible after process exit or due to permissions. Disk reconstruction requires matching PE machine, timestamp, checksum, and size. Runtime patches, JIT code, and modified images can remain unresolved.
- **Decoding:** `iced-x86` decodes x86/x64 forms. Common operations receive deterministic explanations; other valid forms use a fallback explanation. Invalid or unavailable bytes are not fabricated. WOW64 selection uses PE metadata, but broad 32-bit runtime coverage is not certified.
- **Execution mode:** User/kernel classification uses the high-bit address heuristic, not a privilege-mode field in the sample.
- **Bounded retention:** UI/headless queues cap at 8,192/262,144; UI history defaults to 100,000 rows; PID/TID sets cap at 100,000/500,000; lifecycle histories and pending ends at 100,000/500,000; image mappings and late identities at 100,000/262,144; UI module/decode caches at 8,192/32,768. The headless retention limit is 1.5 million samples. In the 15-minute saturated acceptance run it retained 1.5 million and counted 12,867,769 retention drops, while ETW, real-time buffer, capture queue, image-map, and lifecycle loss counters remained zero. This is bounded retention behavior, not a complete trace.
- **Matched-build coverage:** A 60-second final-build matched capture decoded 913,118/950,316 samples (96.086%). Coverage was 96.007% for user mode and 99.716% for kernel mode. The controlled workload PID decoded 827,196/827,203 samples. Unknown identity and unavailable bytes account for unresolved samples; the application does not guess.
- **Resource evidence:** In the 15-minute churn run, private memory peaked at 162,422,784 bytes during capture and working set at 131,854,336 bytes. The post-capture report’s working-set peak was 167,288,832 bytes. Retained cache counts stayed below their configured caps.
- **Native terminal:** Final-build acceptance exercised controls, resize and restoration, normal quit, Ctrl+C, terminal mode restoration, and ETW cleanup. The captured final screen is `../evidence/cpu08-release-terminal.png`.

See [RELEASE_ACCEPTANCE.md](RELEASE_ACCEPTANCE.md) and the `evidence/cpu08-native-*` reports for measured details.
