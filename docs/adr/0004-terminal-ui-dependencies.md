# ADR 0004: crossterm through ratatui's re-export

- Status: accepted
- Date: 2026-12-11

## Decision

The TUI uses `ratatui` 0.30 with `default-features = false, features = ["crossterm"]`
and imports crossterm as `ratatui::crossterm` instead of declaring a direct
`crossterm` dependency.

## Why

ratatui pins a compatible crossterm version; a separate direct dependency
easily drifts to a second, incompatible crossterm in the dependency graph
(two event loops, duplicated code). The re-export guarantees one version.
