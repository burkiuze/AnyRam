# Test fixtures

Synthetic, anonymised platform data. Nothing here was captured from a real
user's machine; values were written by hand to exercise specific code paths.

| Fixture | Purpose |
|---|---|
| `linux/desktop` | Modern kernel: MemAvailable, PSI (some+full), vmstat, cgroup v2 without limit, a normal user process with `smaps_rollup`, a root process whose name contains spaces and parentheses, a kernel thread (must be skipped) and a zombie (no memory lines). |
| `linux/old-kernel` | No `MemAvailable`, no PSI, no vmstat, cgroup v1 only, a malformed `Committed_AS` line. Missing values must become `unsupported`/`error`, never `0`. |
| `linux/container` | 64 GB host with a 512 MiB cgroup v2 limit; container and host figures must be reported separately. |

The fixture trees are consumed by `crates/anyram-platform/tests/linux_fixtures.rs`
through `LinuxSource::with_roots(<fixture>/proc, <fixture>/sys)`.
