# Development Specification — CPU Observer v0.1

## 1. Project objective

Develop a lightweight, native Windows application that provides a live, system-wide view of sampled CPU instructions, decoded into x86-64 assembly and accompanied by concise, deterministic English explanations. The application is primarily an educational and system-observation tool, allowing the user to observe the relationship between processor instructions, applications and operating system activity.

The application must observe actual CPU execution. It must not emulate, simulate or generate artificial instruction streams in production mode.

### Core principles

- System-wide monitoring, not attached to a specific application.
- Include both user-mode and kernel-mode activity where accessible.
- Monitor all logical processors, including the observer itself.
- Observe without intentionally interrupting normal execution.
- Prioritise low resource consumption.
- No LLMs or external AI services.
- No custom kernel driver for the initial release.
- Explicitly distinguish sampled instructions from complete instruction tracing.

## 2. Target environment

| Component | Requirement |
|---|---|
| Operating system | Windows 11, 64-bit |
| Primary test processor | AMD Ryzen 9 8945HS |
| Secondary target | AMD Ryzen 5 5600X |
| Architecture | x86-64 |
| Language | Rust |
| Interface | Terminal-based TUI |
| Distribution | Standalone Windows executable |
| Network requirements | None |
| Administrator privileges | Permitted where required for tracing |

Do not introduce a graphical application framework, web frontend or background service.

## 3. Proposed technology stack

| Component | Technology |
|---|---|
| CPU sampling | Windows Event Tracing for Windows (ETW) |
| Windows integration | Rust `windows` or `windows-sys` crate |
| Instruction decoding | `iced-x86` |
| Terminal interface | `ratatui` |
| Terminal control | `crossterm` |
| Explanation engine | Custom deterministic Rust module |
| Concurrency | Native Rust threads and bounded queues |
| Configuration | Local configuration file |

Codex must validate the feasibility of sampling and instruction resolution before committing to the full implementation.

## 4. Functional requirements

### FR-01 — System-wide instruction sampling

Use Windows ETW CPU profiling events to capture sampled instruction pointers across all logical processors. Capture high-resolution timestamp, logical processor number, instruction pointer, thread ID, process ID, process name, executable module and user-mode or kernel-mode classification where available.

Do not filter out applications, Windows services, drivers or the monitoring application itself. Microsoft's ETW `SampledProfile` event provides the instruction pointer and sampled thread identifier. Process, thread and image-load events can be used to enrich samples. Samples are observations, not a sequential or complete execution trace.

### FR-02 — Instruction resolution and decoding

Resolve sampled instruction pointers to machine-code bytes using supported, read-only Windows mechanisms.

| Priority | Source | Description |
|---|---|---|
| 1 | Live process memory | Read instruction bytes from accessible process memory |
| 2 | Executable image | Resolve address against corresponding executable or DLL on disk |
| 3 | Kernel image | Resolve kernel addresses against matching Windows kernel or driver images |
| 4 | Unresolved | Display sampled address without fabricated assembly |

- Account for ASLR and module relocation.
- Correctly translate virtual addresses into PE image sections and file offsets.
- Verify image identity before using on-disk bytes.
- Distinguish live-memory decoding from image-based reconstruction.
- Handle dynamically generated and JIT-compiled code where accessible.
- Detect 32-bit WOW64 processes and use the appropriate decoding mode.
- Handle process termination, module unloading and PID reuse.
- Never decode arbitrary bytes when address resolution fails.
- Use `iced-x86` to decode instructions and extract structured operand information.

Image-based reconstruction must be identified as such because loaded instructions may differ from on-disk representations due to relocation, runtime modification or hotpatching. Live-memory reads also occur after sampling and cannot guarantee that bytes are unchanged since the sample. Record provenance and do not claim stronger certainty than available evidence supports.

### FR-03 — Process and module identification

Maintain lightweight mappings between thread ID, process ID, process name and loaded modules (base address, image size and image path). Use ETW lifecycle events and supported initial enumeration or rundown mechanisms. Process and module attribution must remain separate: kernel instructions may execute in the context of an ordinary application. If attribution is unavailable, display `Unknown` rather than discarding the sample.

### FR-04 — Deterministic explanation engine

Implement a standalone Rust module translating decoded instructions and structured operands into short, human-readable explanations. Do not use an LLM, external API or text-generation model.

| Instruction | Explanation |
|---|---|
| `mov rax, rbx` | Copy RBX into RAX |
| `mov eax, 10` | Set EAX to 10 |
| `mov rax, [rbx]` | Read memory at RBX into RAX |
| `mov [rbx], rax` | Write RAX to memory at RBX |
| `lea rax, [rbx+8]` | Calculate RBX + 8 into RAX |
| `xor eax, eax` | Set EAX to zero |
| `add rax, 8` | Add 8 to RAX |
| `sub rsp, 20h` | Subtract 32 from the stack pointer |
| `cmp eax, ecx` | Compare EAX with ECX |
| `jne 0x140020` | Jump if the zero flag is clear |
| `push rbp` | Push RBP onto the stack |
| `pop rbp` | Pop the top stack value into RBP |
| `call rax` | Call the function addressed by RAX |
| `ret` | Return to the caller |
| `syscall` | Enter the operating system syscall handler |
| `vaddps ymm0, ymm1, ymm2` | Add packed floating-point values |
| `nop` | Perform no operation |
| `lock xadd [rcx], eax` | Atomically exchange and add |

#### Initial instruction coverage

| Category | Instructions |
|---|---|
| Data movement | MOV, MOVZX, MOVSX, LEA, XCHG |
| Arithmetic | ADD, SUB, MUL, IMUL, DIV, INC, DEC, NEG |
| Logical | AND, OR, XOR, NOT, TEST |
| Comparison | CMP, UCOMISS, UCOMISD |
| Branching | JMP, Jcc, LOOP |
| Functions | CALL, RET |
| Stack | PUSH, POP, ENTER, LEAVE |
| Bit operations | SHL, SHR, SAR, ROL, ROR, BT |
| Conditional operations | CMOVcc, SETcc |
| String operations | MOVS, STOS, LODS, SCAS, CMPS |
| SIMD | Common SSE, AVX and AVX2 instructions |
| System | SYSCALL, SYSRET, CPUID, CLI, STI, HLT |
| Synchronisation | LOCK-prefixed instructions, fences, XADD, CMPXCHG |
| Miscellaneous | NOP, PAUSE, INT |

Implement explanations using decoded instruction identifiers and operand types rather than parsing formatted assembly strings. Explanations should describe instruction semantics, not inferred application intent or unobserved register values. Unsupported instructions must still display correctly decoded assembly with a fallback explanation. Target at least **95% explanation coverage of successfully decoded instructions** during a representative Windows desktop session; fallback descriptions do not count as covered.

## 5. User interface

### UI-01 — Main display

Implement a terminal-based continuously scrolling interface. Illustrative layout (all measurements and instructions below are examples, not captured evidence):

```text
CPU OBSERVER v0.1                                     LIVE
AMD Ryzen 9 8945HS | 16 logical processors | x86-64
Samples/sec: 12842  Decoded: 91.2%  Display/sec: 120
Kernel samples: 28.4%  Active processes: 47  Events lost: 0
--------------------------------------------------------------------------
CPU PROCESS          ASSEMBLY                 EXPLANATION
00  System           mov rax, [rcx]           Read memory into RAX
03  explorer.exe     xor eax, eax             Set EAX to zero
07  dwm.exe          vaddps ymm0, ymm1, ymm2   Add packed floats
12  svchost.exe      test eax, eax            Test EAX against itself
02  System           swapgs                   Exchange GS base values
09  chrome.exe       jne 0x7FF...             Jump if ZF is clear
05  explorer.exe     push rbp                 Push RBP onto stack
01  System           ret                      Return to caller
14  dwm.exe          movaps xmm0, xmm1         Move packed floats
06  chrome.exe       add rsp, 20h             Advance stack by 32 bytes
11  System           lock xadd [rcx], eax     Atomic exchange and add
08  svchost.exe      syscall                  Enter syscall handler
04  explorer.exe     lea rdx, [rax+8]         Calculate RAX + 8 into RDX
15  System           hlt                      Halt processor execution
--------------------------------------------------------------------------
SPACE Freeze | +/- Speed | E Explain | D Details | Q Exit
```

The interface should resemble a technical diagnostic terminal rather than a modern graphical dashboard. Support terminal resizing and maximisation. Use additional horizontal space for addresses, timestamps, module names and longer explanations. Identify byte provenance in the display or details.

### UI-02 — Keyboard controls

| Key | Action |
|---|---|
| Space | Freeze or resume scrolling |
| + / - | Increase / decrease display speed |
| Up / Down | Navigate captured history |
| Page Up / Down | Navigate history by page |
| Home | Navigate to oldest retained sample |
| End | Return to live stream |
| E | Toggle English explanations |
| C | Toggle instruction colour coding |
| A | Toggle instruction addresses |
| M | Toggle module names |
| D | Inspect selected instruction |
| H | Display help |
| Q / Esc | Exit cleanly |

Freezing the display must not suspend Windows or any monitored application. Capture continues into the bounded history buffer.

### UI-03 — Display speeds

| Mode | Display rate (instructions/sec) |
|---|---:|
| Educational | 2 |
| Very slow | 10 |
| Slow | 30 |
| Normal | 120 |
| Fast (default) | 500 |
| Very fast | 1,000 |
| Maximum | As fast as practical |

Display speed must be independent of ETW sampling rate. Select displayed samples across processors and processes without intentionally favouring an application. Maintain separate counters for collected, decoded, displayed and discarded samples. Batch multiple rows per render as needed.

### UI-04 — Instruction colour coding

| Colour | Category |
|---|---|
| Green | General data movement and arithmetic |
| Yellow | Branching and control flow |
| Cyan | Stack operations |
| Purple | SIMD and vector operations |
| Orange | System and privileged instructions |
| White | Other instructions |
| Grey | Unresolved instructions |

### UI-05 — Instruction inspection

When frozen, allow selection and inspection of an instruction and its available information.

```text
INSTRUCTION DETAILS
Timestamp:      10:24:18.123456
Logical CPU:    7
Process:        explorer.exe
PID:            4128
Module:         ntdll.dll
Execution mode: User
Address:        00007FFB812034A0
Machine code:   48 8B 43 10
Assembly:       mov rax, [rbx+10h]
Explanation:    Read a 64-bit value from the memory address
                calculated as RBX + 16, and copy it into RAX.
Category:       Data movement
Destination:    RAX
Source:         Memory
Flags affected: None
Byte source:    Live process memory
```

Do not display register contents or effective memory addresses unless actually captured. A sampled instruction pointer alone does not provide these values.

## 6. Internal architecture

```text
Windows OS (applications, kernel, services, drivers)
    -> ETW capture engine (CPU samples and lifecycle events)
    -> Bounded capture queue
    -> Process resolver (PID, TID, modules)
    -> Code resolver (instruction bytes)
    -> iced-x86 decoder (structured assembly)
    -> Deterministic explanation engine
    -> Bounded instruction history
    -> Terminal interface (live stream, history, statistics, inspection)
```

### Suggested project structure

```text
CPUObserver/
├── Cargo.toml
├── Cargo.lock
├── README.md
├── src/
│   ├── main.rs
│   ├── capture/
│   │   ├── mod.rs
│   │   ├── etw.rs
│   │   └── events.rs
│   ├── resolution/
│   │   ├── mod.rs
│   │   ├── processes.rs
│   │   ├── modules.rs
│   │   ├── memory.rs
│   │   └── pe_image.rs
│   ├── decoder/mod.rs
│   ├── explain/
│   │   ├── mod.rs
│   │   ├── arithmetic.rs
│   │   ├── memory.rs
│   │   ├── control_flow.rs
│   │   ├── simd.rs
│   │   └── system.rs
│   ├── model/
│   ├── history/
│   ├── statistics/
│   ├── configuration/
│   └── ui/
├── tests/
│   ├── fixtures/
│   ├── decoder_tests.rs
│   ├── explanation_tests.rs
│   └── integration_tests.rs
├── tools/validation/
└── docs/
    ├── SPECIFICATION.md
    ├── ARCHITECTURE.md
    ├── LIMITATIONS.md
    └── evidence/
```

Keep platform-specific ETW and Windows memory-access code isolated from decoding, instruction explanation and presentation logic.

## 7. Performance requirements

The application must not become a significant source of the activity it monitors.

| Metric | Target |
|---|---|
| Startup | Under 3 seconds, excluding elevation |
| Application memory usage | Under 100 MiB |
| Maximum application memory usage | 200 MiB |
| Application CPU overhead | Under 3% of total CPU capacity |
| Additional system-wide CPU overhead | Under 5 percentage points |
| Terminal refresh rate | Up to 60 Hz |
| Minimum history capacity | 50,000 samples |
| Default history capacity | 100,000 samples |
| Continuous stability test | 60 minutes |
| Network activity | Zero |

These are engineering acceptance targets, not measured performance figures.

- Decouple capture, resolution, decoding and rendering.
- Use bounded queues and fixed-capacity ring buffers.
- Avoid per-sample heap allocation where practical.
- Cache process handles, module mappings and verified image data.
- Cache decoded instructions and explanations where code identity remains valid.
- Invalidate stale cache entries when processes or modules terminate.
- Batch terminal output.
- Never block the ETW callback on terminal rendering.
- Do not query Windows for process information on every sample.
- Track queue overflow and ETW event loss explicitly.
- Do not attempt to increase system-wide sampling frequency during initial implementation.

If targets cannot be met, investigate and report the bottleneck before requesting changes.

## 8. Statistics and diagnostic information

Maintain cumulative and rolling statistics for total samples received, samples per second, successfully decoded instructions, live-memory versus image-based decoding, unresolved addresses, user-mode versus kernel-mode samples, distribution by logical processor, distribution by process and module, instruction category distribution, explanation coverage, ETW event loss, internal queue overflow, history eviction, samples skipped for display-rate control, application CPU utilisation and memory usage.

Document all counter definitions. Instruction category distributions must be described as sample distributions, not exact counts of instructions executed.

## 9. Security and operational constraints

The application is strictly observational. It must not:

- Modify another process's memory or inject code.
- Attach a debugger to running applications.
- Suspend or terminate monitored processes.
- Install a kernel driver.
- Disable Secure Boot, Defender, VBS or memory integrity.
- Bypass protected-process restrictions or modify Windows security policies.
- Collect arbitrary application memory or user data.
- Transmit captured information externally.
- Automatically start with Windows.

Read only the minimum instruction bytes required for decoding. Administrator elevation may be used for legitimate ETW access. Handle access-denied conditions gracefully. Do not stop or reconfigure existing ETW sessions belonging to other applications. Only stop sessions created and owned by CPU Observer.

## 10. Configuration and command-line interface

Provide a small command-line interface in addition to the interactive terminal.

```powershell
cpuobserver.exe
cpuobserver.exe --speed fast
cpuobserver.exe --speed educational
cpuobserver.exe --no-color
cpuobserver.exe --history 100000
cpuobserver.exe --diagnostics
cpuobserver.exe --help
```

Provide a noninteractive validation mode:

```powershell
cpuobserver.exe --headless --duration 60 --stats-json
```

Headless mode must use the same real ETW capture, resolution and decoding pipeline as interactive mode. Produce machine-readable diagnostic statistics suitable for automated validation by Codex. No instruction recording to disk by default.

## 11. Implementation milestones

### CPU-01 — Native sampling feasibility

**Objective:** Prove system-wide sampled instruction pointers can be captured on the target Windows machine.

Implement minimal Rust project, Windows ETW session creation, real-time CPU sample consumption, processor and thread identification, process and module lifecycle event consumption, basic capture statistics, clean ETW session shutdown and headless diagnostic execution.

Acceptance criteria:

- Real samples captured from multiple processes.
- User-mode and kernel-mode addresses observed.
- Samples observed on all logical processors under a controlled distributed workload.
- Processor and thread attribution validated.
- No custom driver required.
- No existing ETW sessions disrupted.
- Application exits without leaving its ETW session running.

This is a mandatory feasibility gate. Do not proceed using synthetic data if native sampling fails.

### CPU-02 — Machine-code resolution and disassembly

**Objective:** Convert sampled instruction pointers into assembly instructions.

Implement process-memory instruction resolution, PE image-based resolution, kernel module mapping and image-based reconstruction, ASLR-aware address translation, correct x86 and x86-64 decoding, byte-source identification and resolution/decoding caches.

Acceptance criteria:

- Correct decoding against known assembly fixtures.
- Correct resolution from a controlled native test executable.
- Successful live-memory decoding from multiple accessible processes.
- Successful image-based reconstruction from matching modules.
- Demonstrated kernel instruction reconstruction where supported.
- Graceful handling of inaccessible and invalid addresses.
- Measured resolution coverage broken down by user and kernel mode.

Do not silently substitute image bytes for live-memory bytes.

### CPU-03 — Explanation engine

**Objective:** Translate decoded instructions into concise educational descriptions.

Implement structured operand formatting, instruction categorisation, deterministic explanation generation, memory operand descriptions, conditional jump descriptions, common SIMD explanations and safe fallback descriptions.

Acceptance criteria:

- At least 200 distinct instruction test cases.
- Register, immediate and memory operands tested.
- Common 32-bit and 64-bit variants tested.
- RIP-relative addressing tested.
- Distinguish memory loads from address calculations.
- Distinguish signed and unsigned operations.
- Distinguish conditional jump semantics.
- No fabricated register values or execution outcomes.
- Explanation coverage measured against a live Windows workload.

### CPU-04 — Interactive terminal

**Objective:** Deliver the complete user-facing application.

Implement live scrolling assembly, English explanations, process names, logical processor identification, colour coding, speed controls, freeze/resume, history navigation, instruction inspection, terminal resizing and status statistics.

Acceptance criteria:

- All keyboard controls tested.
- Terminal resizing, narrow and wide layouts tested.
- Continuous scrolling from genuine Windows samples.
- No rendering-induced unbounded memory growth.
- Capture continues while display is frozen.
- Terminal state restored correctly after exit.

Codex must perform interactive tests itself using appropriate Windows terminal automation. Retain screenshots and automated interaction evidence. Do not require the project owner to perform routine functional testing.

### CPU-05 — Optimisation and production validation

**Objective:** Deliver a stable, lightweight executable suitable for regular use.

Perform CPU and memory profiling, queue throughput testing, cache performance analysis, ETW event-loss testing, process lifecycle stress testing, continuous operation testing, session conflict testing, privilege/error handling tests and release packaging.

Acceptance criteria:

- 60-minute stability test completed.
- No crashes or uncontrolled memory growth.
- Performance targets measured and reported.
- All automated regression tests pass.
- Application exits cleanly.
- Release executable produced.
- Documentation complete.

## 12. Test strategy

### 12.1 Controlled native test executable

Create a small companion executable containing known assembly instruction sequences. Repeatedly perform deterministic workloads covering arithmetic, memory access, branching, function calls, stack operations and SIMD. Provide known instruction addresses or symbols against which captured and decoded samples can be validated. Use CPU affinity and controlled workloads to demonstrate collection across all logical processors. Do not require every instruction to appear in sampled results; sampling is inherently incomplete.

### 12.2 Real Windows workload

Run the application during a representative Windows desktop session involving Windows idle activity, File Explorer navigation, file copying, browser activity, application launching and termination, CPU-intensive computation, multithreaded computation and normal desktop interaction.

Measure actual capture coverage, decoding accuracy, explanation coverage and monitoring overhead. Use comparable monitoring-enabled and monitoring-disabled workloads when measuring system-wide overhead.

### 12.3 Negative and recovery tests

| Scenario | Expected behaviour |
|---|---|
| Insufficient privileges | Clear error or supported elevation |
| Protected process | Sample retained with unresolved status if bytes unavailable |
| Invalid instruction address | No crash or fabricated instruction |
| Process exits during resolution | Graceful recovery |
| PID or TID reused | No stale attribution |
| Module unloaded | Mapping invalidated |
| Incorrect image version | Image decoding rejected |
| Unsupported instruction | Assembly displayed with fallback explanation |
| Capture queue full | Controlled dropping and accurate counters |
| Existing ETW session | No interference |
| Terminal resized | Layout adapts |
| Display frozen | Capture continues |
| Ctrl+C | Resources released |
| Extended operation | Memory remains bounded |

### 12.4 Automated quality gates

Run and retain results:

```powershell
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --workspace
cargo test --workspace --release
cargo build --release
```

All Windows-specific integration tests must execute on an actual Windows environment. Compilation or mocked ETW streams are not sufficient evidence of native capture functionality.

## 13. Deliverables

| Deliverable | Description |
|---|---|
| `cpuobserver.exe` | Standalone production executable |
| Rust source | Complete, documented implementation |
| `README.md` | Installation and usage instructions |
| `SPECIFICATION.md` | Authoritative project requirements |
| `ARCHITECTURE.md` | Internal architecture and design decisions |
| `LIMITATIONS.md` | Known technical limitations |
| Test executable | Controlled instruction sampling workload |
| Automated tests | Unit, integration and regression tests |
| Validation scripts | Repeatable native Windows validation |
| Evidence directory | Logs, measurements and screenshots |
| Release package | Executable and required documentation |

## 14. Development governance

Codex must:

1. Establish the project repository and commit this specification before implementation.
2. Treat the specification as authoritative.
3. Implement milestones in sequence.
4. Validate each milestone before proceeding.
5. Record tested source revisions and validation evidence.
6. Investigate failures rather than weakening tests to obtain passing results.
7. Document deviations from the specification.
8. Avoid unnecessary frameworks or dependencies.
9. Report each milestone as `PASS`, `PARTIAL`, `FAIL` or `BLOCKED`.
10. Never claim native functionality tested only with synthetic fixtures.

Proceed autonomously through all five milestones where requirements can be satisfied. Stop for architectural approval only if a significant requirement must change, particularly if kernel drivers, unsupported Windows interfaces or security-policy changes become necessary.

## 15. Explicitly out of scope

- Complete, lossless CPU instruction tracing.
- Application filtering.
- Breakpoints and debugger functionality.
- Register or stack snapshots.
- CPU emulation.
- Instruction execution modification.
- Hardware performance counter analysis.
- AI-generated explanations.
- Graphical dashboards.
- Remote monitoring.
- Linux or ARM support.

These exclusions are intentional to keep the initial project small and achievable.

## 16. Technical references

- [Microsoft — ETW SampledProfile event](https://learn.microsoft.com/en-us/windows/win32/etw/sampledprofile)
- [Microsoft — ETW Event Trace Properties](https://learn.microsoft.com/en-us/windows/desktop/ETW/event-trace-properties)
- [Microsoft — CPU Sampling by Process](https://learn.microsoft.com/en-us/previous-versions/windows/desktop/xperf/cpu-sampling-by-process)
- [Microsoft — Core Instrumentation Events](https://learn.microsoft.com/en-us/archive/msdn-magazine/2009/october/core-instrumentation-events-in-windows-7-part-2)
- [iced-x86 Rust documentation](https://docs.rs/iced-x86/latest/iced_x86/)

## Final instruction to Codex

Implement CPU Observer v0.1 according to this specification, starting with CPU-01. The primary success criterion is a functioning Windows terminal application allowing the user to watch genuine, system-wide sampled assembly instructions continuously scroll across the screen, with process identification and concise English explanations.

Prioritise correctness, educational value, lightweight operation and honest representation of captured data over feature expansion.

**Design assumptions and outstanding uncertainty:** Rust, ETW, Ratatui, a 100 MiB memory target and a 100,000-sample history are initial engineering defaults. The principal technical uncertainty is reliably obtaining instruction bytes, particularly for Windows kernel activity. The first two milestones are mandatory feasibility gates; neither has yet been validated on the target hardware. Actual decoding coverage and overhead must be measured, not assumed.
