# Metrics and their meaning

All byte values are unsigned 64-bit integers. Human output uses IEC units
(KiB = 1024 B, MiB, GiB). Timestamps are UTC (RFC 3339 in JSON, epoch ms
in SQLite); durations are measured on the monotonic clock.

Every system metric is a `Metric<T>`:

```json
{ "value": 16013316096, "status": "available", "source": "/proc/meminfo:MemAvailable", "quality": "exact" }
{ "value": null, "status": "unsupported", "reason": "zram/zswap accounting is not reported in this release" }
```

`status` is one of `available`, `unsupported`, `permission_denied`,
`not_collected`, `error`. `quality` is `exact` (read directly), `derived`
(computed from exact values, `reason` says how) or `estimated`.

## System

| Field | Meaning | Linux | Windows | macOS |
|---|---|---|---|---|
| `total_bytes` | Physical RAM visible to the OS | `MemTotal` | `ullTotalPhys` | `hw.memsize` |
| `available_bytes` | Memory that can be given to programs without swapping | `MemAvailable` | `ullAvailPhys` | sysinfo estimate |
| `free_bytes` | Completely unused pages (normally small, and that is fine) | `MemFree` | unsupported | sysinfo |
| `cache_bytes` | Reclaimable file cache | `Cached + Buffers + SReclaimable − Shmem` | `SystemCache` (overlaps available) | unsupported |
| `used_estimate_bytes` | `total − available`; **never** a sum of process RSS | derived | derived | derived |
| `swap_*` | Swap/page-file use | `SwapTotal/SwapFree` | unsupported (commit is shown instead) | `vm.swapusage` |
| `commit_*` | Committed virtual memory vs limit | `Committed_AS`, `CommitLimit` | `CommitTotal`, `CommitLimit` | unsupported |
| `commit_limit_enforced` | Whether reaching the limit fails allocations | `vm.overcommit_memory == 2` | always true | — |
| `psi` | Share of time tasks stalled on memory | `/proc/pressure/memory` | — | — |
| `native_pressure` | OS pressure level | — | — | `kern.memorystatus_vm_pressure_level` |
| `paging` | Swap-in/out pages, major faults since boot | `/proc/vmstat` | unsupported | unsupported |
| `cgroup` | cgroup v2 limit/current of AnyRAM's own cgroup | `memory.max`, `memory.current` | — | — |

## Processes

| Field | Meaning |
|---|---|
| `identity` | `{pid, start_time_ms}`. Two samples are the same process only if both match. Without a readable start time a process is shown but never tracked or targeted |
| `rss_bytes` | Resident set / working set, **includes shared pages**: do not add up |
| `anon_rss_bytes` | Linux: private anonymous resident memory (`RssAnon`), the growth metric of choice |
| `private_commit_bytes` / `private_working_set_bytes` | Windows: `PrivateUsage` / `PrivateWorkingSetSize` |
| `pss_bytes`, `uss_bytes` | Linux `smaps_rollup`: proportional / unique set size (deep reads only) |
| `cpu_percent` | Percent of **all logical CPUs combined** (100 % = whole machine) |
| `access` | `full`, `partial` (some values need privileges) or `denied` |

## Pressure levels

`Unknown < Normal < Elevated < High < Critical`. Each signal has three
thresholds (Elevated/High/Critical); defaults in `Config::default()`:

| Signal | Elevated | High | Critical |
|---|---|---|---|
| Available ratio (below) | 20 % | 10 % | 5 % |
| PSI some avg10 | 5 % | 15 % | 30 % |
| PSI full avg10 | 1 % | 5 % | 15 % |
| Commit ratio (only if enforced) | 80 % | 90 % | 97 % |
| Swap-in rate | 1 MiB/s | 10 MiB/s | 50 MiB/s |

- A level must persist for `consecutive_samples` (3) before it is reported;
  falling back requires the signal to clear the threshold by a 15 % margin.
- A single elevated signal with calm corroborating signals is capped
  (`capped_single_signal`), so one noisy metric cannot report Critical.
- Missing signals are listed; with no usable signal the level is `Unknown`.

These thresholds are heuristic starting points, not universal truths.

## Growth detection (“suspected sustained memory growth”)

Per process identity, on the growth metric (private commit on Windows,
anonymous RSS + swap on Linux, RSS otherwise):

1. Ignore the first 120 s (warm-up); require ≥ 600 s and ≥ 100 samples.
2. Take per-bucket minima ("floors") so garbage-collection sawtooth does not
   count as growth; estimate the slope with Theil–Sen.
3. Require total growth ≥ 32 MiB, ≥ 60 % rising buckets, max drawdown
   < 50 % of growth, and a late-window rate ≥ 30 % of the overall rate.
4. Confidence `low/medium/high` from duration, consistency and gaps.

A restart (new start time) starts a new series. The result is always a
suspicion with evidence and limitations, never a confirmed leak.

## Prediction

Linear fit of `used_estimate` over the last gap-free window (15–60 min),
refused when the data is too short or too noisy.
Projections for 5 and 15 minutes include a range and are clamped to
`[0, total]`.
