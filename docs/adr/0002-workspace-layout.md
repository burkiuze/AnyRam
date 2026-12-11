# ADR 0002: Workspace layout and the desktop crate outside it

- Status: accepted
- Date: 2026-12-11

## Decision

Five library/binary crates in one Cargo workspace (`anyram-core`,
`-platform`, `-analysis`, `-storage`, `-cli`). Dependencies point one way:
core ← platform, core ← analysis ← storage, everything ← cli.

`apps/desktop/src-tauri` is **excluded** from the root workspace and has its
own `Cargo.lock`. It depends on the library crates by path.

## Why

- `cargo build/test/clippy --workspace` for the CLI must not require
  WebKitGTK/WebView2 system libraries or Node.js. CI jobs for the CLI stay
  fast and portable.
- The analysis crate depends only on core, so all rules are testable with
  synthetic data and shared verbatim by CLI, TUI and desktop.

## Consequences

- Two lockfiles are committed (`Cargo.lock`, `apps/desktop/src-tauri/Cargo.lock`);
  dependency updates must touch both.
- The desktop crate repeats lint and profile settings instead of inheriting them.
