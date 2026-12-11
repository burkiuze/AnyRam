# Benchmarks: AnyRAM's own resource use

This page records what has actually been measured, how, and where. The
performance figures in the design brief (idle CPU, memory, startup time,
binary size) are **goals**; a goal is only called met below when a
measurement backs it, on the platform named.

## Environment

All numbers below come from one environment:

- Ubuntu 24.04 container, x86_64, 4 vCPUs, 15.7 GiB RAM, kernel 6.18,
  cgroup v2 (no memory limit), PSI available.
- Release builds (`--release`, profile in `Cargo.toml`), Rust 1.97 stable.
- The desktop app ran under Xvfb with WebKitGTK **software rendering**
  (`WEBKIT_DISABLE_COMPOSITING_MODE=1`, no GPU, no window manager).

Nothing has been measured on Windows, macOS, or a Linux desktop with a GPU.
Expect different numbers there, especially for the desktop app (WebView2 and
WKWebView behave differently from WebKitGTK).

## Method

- CPU: `utime + stime` from `/proc/<pid>/stat`, sampled after a 5 s warm-up
  and again 60 s later, as a percentage of **one** core. The kernel clock
  tick is 10 ms, so the resolution over 60 s is about 0.017 percentage
  points.
- Memory: `VmRSS` at the end of the window and peak (`VmHWM` or
  `getrusage` max RSS via `/usr/bin/time -f %M`).
- At least three runs; the median is reported, the full spread is shown.
- Script: [`scripts/measure.sh`](../scripts/measure.sh) reproduces the CLI
  measurement.

## CLI (`anyram`)

| Measurement | Result |
|---|---|
| Release binary size (Linux x86_64, not stripped further) | 5,154,296 bytes (4.9 MiB) |
| `anyram status --json`, wall time (3 runs) | 0.50 s each; this is by design: two samples 0.5 s apart are needed for rates |
| `anyram status --json`, peak RSS (3 runs) | 4,988–5,204 KiB, median ≈ 5.0 MiB |
| `anyram doctor`: system snapshot | ≈ 0.2 ms |
| `anyram doctor`: full process scan | ≈ 1.1 ms (12 processes in the container) |

`monitor --record --interval 2s`, 60 s window after 5 s warm-up, history
written to a temporary SQLite database:

| Run | CPU (% of one core) | RSS at end | Peak RSS | Database after ~65 s |
|---|---|---|---|---|
| 1 | 0.133 | 7,184 KiB | 7,144 KiB* | 94,208 bytes |
| 2 | 0.133 | 7,152 KiB | 7,064 KiB* | 94,208 bytes |
| 3 | 0.116 | 7,164 KiB | 7,088 KiB* | 106,496 bytes |
| **Median** | **0.133** | **7,164 KiB (≈ 7.0 MiB)** | — | **94,208 bytes** |

\* `getrusage` reports max RSS slightly differently from `VmRSS`; treat both
as ≈ 7 MiB.

The container has only a dozen processes. Process scanning scales with
the process count, so a desktop with 300–500 processes will cost more; that
has not been measured.

## Desktop app (`anyram-desktop`, Tauri 2)

| Measurement | Result |
|---|---|
| Release binary size (Linux x86_64) | 9,278,584 bytes (8.8 MiB) |
| `.deb` bundle | 3.83 MiB |
| Frontend bundle | JS 300.1 kB (91.6 kB gzip), CSS 12.8 kB |

Single 60 s windows (one run each — fewer than the three runs the method
asks for, so treat them as indicative), Processes page open, 2 s sampling,
history enabled:

| Process | Visible: CPU / RSS | Hidden (window unmapped): CPU |
|---|---|---|
| `anyram-desktop` (Rust backend) | 0.67 % / ≈ 164 MiB | 0.12 % |
| `WebKitWebProcess` (UI) | 1.78 % / ≈ 181 MiB | 0.17 % |
| `WebKitNetworkProcess` | 0.08 % / ≈ 46 MiB | — |

While hidden, the sampler drops to the low-power interval (10 s) and the
UI stops receiving ticks; spacing of 10 s was confirmed in the history
database. The backend's RSS includes the GTK/WebKit libraries mapped into
the process; the CLI shows the engine itself needs ≈ 7 MiB.

Not measured yet: startup time, idle memory after hours of running, any
GPU-accelerated configuration, any Windows or macOS build.

## Goals versus measurements

| Goal (design brief) | Status |
|---|---|
| Low idle CPU for background monitoring | CLI: met in this container (≈ 0.13 % of one core at 2 s). Desktop hidden: ≈ 0.3 % combined. Desktop visible: ≈ 2.5 % combined with software rendering — higher than we want; needs measurement with a GPU |
| Small memory footprint | CLI: ≈ 7 MiB. Desktop: ≈ 390 MiB across three processes under software rendering — dominated by the WebView |
| Fast startup | not measured |
| Small binaries | CLI 4.9 MiB, desktop 8.8 MiB (Linux) |

## Re-running

```sh
cargo build --release -p anyram-cli
scripts/measure.sh target/release/anyram
```

For the desktop app, build with `npm run tauri build`, start the binary,
and sample `/proc/<pid>/stat` for the backend and its `WebKit*` children the
same way.
