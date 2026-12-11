# Platform matrix

What each adapter actually reads in this release. "Unsupported" values are
reported as `null` with a reason, never as zero. `anyram doctor` prints the
live matrix for the machine it runs on.

Verification status (be precise about what was tested):

| Platform | Compiles | Unit/fixture tests run | Run on real hardware by the authors |
|---|---|---|---|
| Linux x86_64 | yes | yes | Ubuntu 24.04 container (kernel 6.18, cgroup v2, PSI) |
| Windows x86_64 | clippy clean for `x86_64-pc-windows-gnu`; CI (MSVC) configured, not yet run | not yet (CI configured) | not yet |
| macOS arm64 / x86_64 | clippy clean for `aarch64-apple-darwin` (core, platform, analysis); CI configured, not yet run | not yet (CI configured) | not yet |

## System metrics

| Metric | Linux (procfs) | Windows (windows-sys) | macOS (sysinfo + sysctl) |
|---|---|---|---|
| total | `MemTotal` | `GlobalMemoryStatusEx` | `hw.memsize` |
| available | `MemAvailable` | `ullAvailPhys` (standby + free + zero) | sysinfo estimate (differs from Activity Monitor) |
| free | `MemFree` | unsupported | sysinfo |
| cache | derived from meminfo | `GetPerformanceInfo.SystemCache` (overlaps available) | unsupported |
| swap | `SwapTotal`/`SwapFree` | unsupported (commit is the meaningful figure) | `vm.swapusage` |
| commit | `Committed_AS` / `CommitLimit` (+ enforced flag) | `CommitTotal` / `CommitLimit` | unsupported (no commit limit concept) |
| compressed | unsupported (zram/zswap) | unsupported | unsupported |
| PSI | `/proc/pressure/memory` (kernel ≥ 4.20 with PSI enabled) | — | — |
| native pressure | — | — | `kern.memorystatus_vm_pressure_level` |
| paging | `/proc/vmstat` | unsupported | unsupported |
| cgroup | v2 only (`memory.max`, `memory.high`, `memory.current`, swap) | — | — |

## Process metrics

| Metric | Linux | Windows | macOS |
|---|---|---|---|
| identity start time | `/proc/<pid>/stat` starttime + `btime` | `GetProcessTimes` | sysinfo |
| name | `comm` (15 chars) | sysinfo | sysinfo |
| RSS | `VmRSS` | `WorkingSetSize` | sysinfo (RSS, not physical footprint) |
| anon / private | `RssAnon` | `PrivateUsage`, `PrivateWorkingSetSize` (EX2 → EX fallback) | unsupported |
| swap | `VmSwap` | unsupported | unsupported |
| PSS / USS | `smaps_rollup` (deep reads, may need same user or root) | unsupported | unsupported |
| CPU | `utime+stime` deltas / all CPUs | sysinfo | sysinfo |
| kernel threads | skipped (`PF_KTHREAD`) | PID 0/4 reported as denied | — |

## Known gaps / next steps

- Windows: page file usage (`PdhGetFormattedCounterValue` or
  `NtQuerySystemInformation`), free/zero lists, paging rates.
- macOS: compressor pages (`vm_statistics64`), physical footprint
  (`proc_pid_rusage`), file-backed cache.
- Linux: cgroup v1, zram/zswap accounting, full process names from
  `/proc/<pid>/cmdline` are deliberately not read (privacy).
