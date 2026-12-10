# Contributing

CPU Observer v1.0.0 is feature-complete and development is closed. Maintenance is best-effort; focused fixes for correctness, safety, documentation, or reproducible build problems may be considered.

Before opening a pull request:

1. Describe the problem and the smallest proposed change.
2. Avoid adding application features or changing release behavior without first discussing the scope in an issue.
3. Run `cargo fmt -- --check`, `cargo clippy --locked --all-targets -- -D warnings`, `cargo test --locked`, and `cargo test --locked --release` on Windows.
4. Do not attach raw ETW traces or logs containing process identifiers, usernames, or machine-specific paths. Summarize results and sanitize any necessary evidence.
5. Keep changes focused and explain any platform-specific validation that hosted CI cannot perform.

Pull requests are reviewed on a best-effort basis; opening one does not imply ongoing feature development.
