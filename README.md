# AnyRAM

**Understand your memory. Optimize your system. Own your performance.**

![AnyRAM desktop Overview page with live memory, pressure and usage chart](docs/screenshots/overview.png)

AnyRAM is a local, cross-platform memory observability tool written in Rust.
It explains how your computer uses memory — pressure, cache, swap, commit,
per-process usage and suspected sustained growth — and gives
evidence-based, read-only suggestions.

AnyRAM is **not** a "RAM cleaner". It never kills processes, never clears
caches, never changes registry/kernel settings and never asks for elevated
privileges. Everything runs offline; there is no telemetry, no account and
no network access.

> Status: early development (0.1.0, unreleased). Linux is the most
> complete and the only platform the authors have run. Windows and macOS
> code is cross-checked with `cargo clippy` for those targets and a CI
> matrix is configured, but neither has been run on real hardware yet. See
> [platform matrix](docs/platform-matrix.md) and [limitations](#limitations).

## Features

| Area | What you get |
|---|---|
| System metrics | Total, available, free, cache (reclaimable), used estimate, swap, commit — each value carries its source, quality (exact/derived/estimated) and an explicit *unsupported / permission denied* status instead of a fake zero |
| Memory pressure | Normal / Elevated / High / Critical / Unknown from several signals (available ratio, Linux PSI, swap-in rate, enforced commit ratio, container limit) with hysteresis; never from a single RAM percentage |
| Processes | PID + start-time identity (safe against PID reuse), RSS, anonymous/private, PSS/USS (Linux, on demand), CPU (normalised to all CPUs), trend |
| Growth detection | “Suspected sustained memory growth” using robust statistics (Theil–Sen on memory floors, drawdown and late-rate checks, confidence grading). Never “confirmed leak” |
| Prediction | 5 / 15 minute projections of used memory with ranges, only with ≥ 15 min of gap-free history |
| Recommendations | Explainable suggestions with evidence, limitations and expected benefit; protected/system processes and AnyRAM itself are never suggested |
| History | Local SQLite (WAL, migrations, 7-day retention, per-minute downsampling, 100 MiB quota); export JSON/CSV with formula-injection-safe CSV; delete; disable |
| Developer Mode | Measure a running PID or a command launched as executable + argv; median/p95/peak RSS, growth rate; JSON/CSV export; compare two reports |
| Gaming Mode | Before/during captures of a user-defined workload, background consumers list, comparison. No automatic actions, no FPS promises |
| Interfaces | CLI (JSON + NDJSON output), terminal UI (Ratatui), desktop app (Tauri 2 + React) |
| Languages | Desktop UI in English and Turkish |

## Install and run

AnyRAM is not published yet; build it from source.

Requirements: Rust stable (1.85+, edition 2024). For the desktop app also
Node.js 20+ and the [Tauri 2 prerequisites](https://v2.tauri.app/start/prerequisites/)
(on Debian/Ubuntu: `libwebkit2gtk-4.1-dev libgtk-3-dev librsvg2-dev libsoup-3.0-dev`).

```sh
# CLI + TUI
cargo build --release -p anyram-cli
./target/release/anyram status

# Desktop app (Linux example)
cd apps/desktop
npm ci
npm run tauri dev          # development
npm run tauri build        # release bundle (deb/AppImage/msi/dmg per platform)
```

## CLI examples

```sh
anyram status                       # one-shot status, pressure, top processes
anyram status --json                # versioned JSON (schema_version "1.0")
anyram monitor --interval 2s        # live; Ctrl+C stops cleanly
anyram monitor --json --record      # NDJSON on stdout, history written to SQLite
anyram processes --sort memory --limit 20
anyram inspect --pid 1234           # every metric of one process, incl. PSS/USS on Linux
anyram analyze --duration 30s       # pressure, prediction, growth, recommendations
anyram optimize --preview           # read-only suggestions; nothing is changed
anyram leaks --duration 15m         # suspected sustained growth
anyram leaks --from-history         # analyse recorded history instead
anyram benchmark --pid 1234 --duration 5m --output a.json
anyram benchmark --duration 60s --output b.json -- ./my-test --flag
anyram compare a.json b.json
anyram report --format md --output report.md
anyram history stats
anyram history export --format csv --output hist   # hist-system.csv, hist-processes.csv
anyram history delete --yes
anyram gaming check --workload game.exe
anyram tui
anyram doctor                       # capabilities, permissions, AnyRAM's own cost
```

Exit codes: `0` success, `1` runtime error, `2` usage error. Logs go to
stderr (`-v`, `-vv` or `ANYRAM_LOG=debug`); `NO_COLOR` and non-TTY output
are respected. The CLI never starts the GUI.

`--json` documents share an envelope: `schema_version`, `kind`,
`anyram_version`, `generated_at` (UTC, RFC 3339). See
[docs/json-schema.md](docs/json-schema.md).

## Desktop app

Pages: Overview, Processes (virtualised table + detail drawer), Memory
Health, Optimize (preview only), Developer, Gaming, Settings. Dark graphite
theme with a mint accent and a light theme; keyboard navigation, screen
reader labels, reduced motion, status shown with icons and text (never
color alone).

The app runs one sampler and stops it — flushing history — when the window
closes. It does not keep running in the background. Opened in a plain
browser during development (`npm run dev`), the UI uses synthetic data and
says so in a permanent “Demo data” banner; release builds do not contain the
demo code.

## Privacy

- Offline only. No telemetry, tracking SDKs, update checks or accounts.
- Not collected: command lines, executable paths, user names, environment
  variables, file contents. Process *names* are collected.
- History is stored locally (OS data directory, `history.db`), limited by
  retention and a disk quota, and can be paused, exported, deleted or
  turned off. A corrupt database is never deleted automatically; live
  monitoring keeps working without it.
- The CLI writes history only with `monitor --record`; the desktop app
  writes it by default and explains this on first start.

Details: [docs/privacy.md](docs/privacy.md).

## Platform support

| | Linux | Windows | macOS |
|---|---|---|---|
| Build & tests | run locally; CI configured | cross-target clippy locally; CI configured (tests not yet run) | cross-target clippy locally; CI configured (tests not yet run) |
| System memory | full (`/proc/meminfo`) | total/available/cache/commit | total/available/free/swap |
| Pressure signals | PSI, swap-in, available, commit, cgroup v2 | available, commit | native pressure level, available |
| Process PSS/USS | yes (`smaps_rollup`) | private working set / commit | no |
| Measured by the authors | Ubuntu 24.04 container, x86_64 | not yet | not yet |

Full matrix with sources and gaps: [docs/platform-matrix.md](docs/platform-matrix.md).

## Limitations

- Linux process names come from `comm` and are truncated to 15 characters.
- Benchmarks measure the target process only, not its children.
- Windows: swap, free page lists, paging rates and compression are not read.
- macOS: compressed memory, file cache and physical footprint are not read.
- cgroup v1 is not supported (v2 only).
- Desktop app's own memory includes a separate WebView process that is not
  counted in “AnyRAM itself uses …”.
- Engine-generated explanations are English even when the UI is Turkish.
- Performance targets in the design are goals; see
  [docs/benchmarks.md](docs/benchmarks.md) for what has actually been measured.

## Repository layout

```
crates/anyram-core       data model, metrics, sampler, config, units
crates/anyram-platform   Linux procfs, Windows (windows-sys), macOS (sysinfo) collectors
crates/anyram-analysis   pressure, growth detection, prediction, recommendations
crates/anyram-storage    SQLite history, retention, export
crates/anyram-cli        `anyram` binary and terminal UI
apps/desktop             Tauri 2 + React + TypeScript desktop app
tests/fixtures           synthetic /proc and /sys trees
docs                     architecture, metrics, privacy, ADRs, benchmarks
```

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Security issues: [SECURITY.md](SECURITY.md).

## Roadmap

- Windows: page file usage, standby/free lists, performance-counter paging rates
- macOS: compressor size and physical footprint via `proc_pid_rusage`
- Child-process aggregation for benchmarks
- Signed release artifacts, SBOM, packaging for each platform

## License

Apache License 2.0 — see [LICENSE](LICENSE). Why not MIT: [ADR 0001](docs/adr/0001-license.md).
