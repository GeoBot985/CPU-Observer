# Security policy

CPU Observer is feature-complete and maintained on a best-effort basis. It has no hosted service or network protocol.

To report a security issue privately, use GitHub's **Report a vulnerability** action on this repository if private vulnerability reporting is enabled. Otherwise contact the repository owner through the email address listed on their GitHub profile. Please include the affected version, Windows version, steps to reproduce, and any relevant sanitized logs. Do not include access tokens, private process data, or unrelated personal information in a public issue.

The application requires administrator elevation and `SeSystemProfilePrivilege` to start system-wide ETW profiling. It reads process memory read-only where access is permitted and does not install a kernel driver.
