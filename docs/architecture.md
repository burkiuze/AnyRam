# Architecture

AnyRAM is a Cargo workspace with one rule: **Rust is the single source of
truth.** The CLI, the terminal UI and the desktop app all call the same
collectors and the same analysis code, so they always agree.

```
            ┌──────────────────────── anyram-cli (bin: anyram, TUI) ─┐
            │                                                        │
 OS APIs ─▶ anyram-platform ─▶ anyram-core::Sampler ─▶ anyram-analysis::Analyzer
 (/proc,    (MemorySource)      (one thread,           (pressure, history,
  windows-sys,                   bounded channel)        growth, prediction,
  sysinfo)                              │                recommendations)
                                        └──▶ anyram-storage::StorageWriter ─▶ SQLite
            │                                                        │
            └──────────── apps/desktop/src-tauri (Tauri 2) ──────────┘
                                   │ typed commands + one "tick" event
                                   ▼
                         React + TypeScript UI (apps/desktop/src)
```

## Crates

| Crate | Depends on | Responsibility |
|---|---|---|
| `anyram-core` | serde, thiserror, tracing | `Metric<T>` with availability/quality/source, `SystemSnapshot`, `ProcessSample`, `ProcessIdentity` (PID + start time), `MemorySource` trait, `Sampler`, `Config`, units, UTC time |
| `anyram-platform` | core, libc, windows-sys, sysinfo | Linux procfs collector (own parser, fixture-tested), Windows collector (all `unsafe` in `windows/ffi.rs`), macOS via sysinfo + sysctl |
| `anyram-analysis` | core | pressure evaluator with hysteresis, bounded histories, growth detector, prediction, recommendation rules, benchmark and gaming summaries, CSV helpers |
| `anyram-storage` | core, analysis, rusqlite (bundled) | schema migrations, WAL, retention, downsampling, quota, background writer, export |
| `anyram-cli` | all of the above, clap, ratatui | `anyram` command, NDJSON, TUI |
| `apps/desktop/src-tauri` | all library crates, tauri | desktop engine and IPC; excluded from the root workspace so CLI builds never need WebView libraries |

## Sampling

- One `Sampler` thread per process (CLI command or desktop app). It owns the
  `MemorySource`, lowers its own scheduling priority, and sends samples
  through a bounded `sync_channel` (capacity 8). When the consumer is slow,
  new samples are dropped and counted, never queued without bound.
- Interval 1–60 s (default 2 s), changeable at runtime; pausing and
  interruptible sleep use a `Condvar`.
- Sleep/resume and stalls are detected as *gaps* (elapsed > 2.5 × interval).
  Rates, projections and growth slopes never span a gap.
- Expensive per-process metrics (Linux `smaps_rollup` → PSS/USS) are only
  read for explicitly requested "deep" targets.

## Desktop app

- `Engine` (src-tauri/src/engine.rs) starts the sampler, an analysis worker
  thread and (if enabled) the history writer. It is created once in
  `setup` and shut down on `RunEvent::Exit`: the sampler stops and history
  is flushed. Closing the window quits; there is no hidden background mode.
- The worker emits a single small event, `anyram://tick`, at most once per
  sample (and only while the window is visible, except for pressure
  changes). Pages pull what they need through typed commands; large data
  (charts) is downsampled in Rust (≤ 360 points, min/max per bucket).
- While the window is hidden the sampling interval switches to
  `low_power_interval_secs` (default 10 s).
- Security: only the app's own commands plus `core:event:allow-listen/unlisten`
  are granted (capabilities/default.json); no shell, fs, http or opener
  plugins. CSP is `default-src 'self'`, no remote content. File comparison
  uses an `<input type=file>` read in the WebView and strict JSON parsing in
  Rust; exports go to the user's Downloads folder.
- The IPC contract is checked from both sides: a Rust test serialises real
  payloads and compares their keys with `src/ipc/__contract__/*.json`; the
  TypeScript tests validate the same fixtures against the UI's expectations.

## Error handling

- Missing, unsupported, permission-denied and transient errors are distinct
  (`Availability`), surfaced in JSON and UI; never turned into zero.
- No `unwrap`/`expect` in production code (clippy `unwrap_used`/`expect_used`
  are warnings, CI runs with `-D warnings`; tests may use them).
- A broken or locked database disables persistence for the session with a
  visible message; live monitoring continues; the file is never deleted.

See also: [metrics](metrics.md), [privacy](privacy.md),
[platform matrix](platform-matrix.md), [JSON schema](json-schema.md),
[ADRs](adr/).
