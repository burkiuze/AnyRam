# ADR 0003: History is opt-in for the CLI, on by default in the desktop app

- Status: accepted
- Date: 2026-12-11

## Decision

- CLI: only `anyram monitor --record` writes history. One-shot commands
  (`status`, `analyze`, `leaks`, …) never write to disk.
- Desktop app: history is on by default (7 days, 100 MiB quota) and the
  first start shows a notice explaining what is stored, with the controls
  to pause, export, delete or disable it.
- `history.enabled = false` in the configuration disables writing in both;
  `monitor --record` then fails with a usage error instead of silently
  recording nothing.

## Why

Trends, growth detection and the Memory Health page need history in the
desktop app, which runs for long periods. CLI invocations are often
scripted; writing a database as a side effect would surprise users.
