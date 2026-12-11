# Changelog

All notable changes to this project are documented here. The format is
based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the
project uses [Semantic Versioning](https://semver.org/). The JSON output
has its own `schema_version` (currently `1.0`).

## [Unreleased]

### Added

- Rust workspace: `anyram-core`, `anyram-platform`, `anyram-analysis`,
  `anyram-storage`, `anyram-cli`.
- Linux procfs collector with PSI, cgroup v2, `smaps_rollup`, kernel-thread
  filtering and PID-reuse-safe identities; Windows (windows-sys) and macOS
  (sysinfo + sysctl) collectors.
- Single sampler thread with bounded channel, runtime interval/pause and
  sleep/stall gap detection.
- Pressure evaluation with hysteresis and single-signal capping; suspected
  sustained growth detection; 5/15-minute projections; explainable
  recommendations.
- SQLite history with migrations, WAL, retention, per-minute downsampling,
  disk quota, export (JSON/CSV with formula-injection guard) and delete.
- CLI: `status`, `monitor` (NDJSON), `analyze`, `optimize --preview`,
  `leaks`, `processes`, `inspect`, `benchmark`, `compare`, `report`,
  `history`, `gaming`, `config`, `tui`, `doctor`.
- Desktop app (Tauri 2 + React + TypeScript): Overview, Processes,
  Memory Health, Optimize, Developer, Gaming, Settings; English and
  Turkish; dark and light themes; first-run privacy notice.
- CI workflow (Linux/Windows/macOS), cargo-deny configuration, docs and ADRs.

### Fixed

- Sampler no longer reports a sampling gap when the interval is shortened
  (e.g. when the desktop window becomes visible again).
- Tests: close SQLite connections before deleting temp directories (Windows),
  accept enum-valued metrics such as the macOS pressure level, and keep the
  benchmark child process detached from the test harness pipes.
