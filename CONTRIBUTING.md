# Contributing to AnyRAM

Thanks for helping! AnyRAM values **correctness > safe operation > low
resource use > platform compatibility > visuals > feature count**. A
smaller change that is right and tested beats a bigger one that guesses.

## Development setup

```sh
# Rust (stable, 1.85+)
cargo build --workspace
cargo test --workspace

# Desktop app (needs Node.js 20+ and the Tauri 2 system prerequisites)
cd apps/desktop
npm ci
npm run dev            # browser, demo data (clearly labelled)
npm run tauri dev      # real app with the Rust engine
```

Useful environment variables: `ANYRAM_DATA_DIR`, `ANYRAM_CONFIG_DIR`
(keep your real history out of experiments), `ANYRAM_LOG=debug`.

## Before you open a pull request

Run `scripts/check.sh` (or the commands inside it):

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
(cd apps/desktop && npm run lint && npm run typecheck && npm test && npm run build)
(cd apps/desktop/src-tauri && cargo clippy --all-targets -- -D warnings && cargo test)
cargo deny check   # optional locally: cargo install cargo-deny
```

PR checklist:

- [ ] Tests for new behaviour (fixtures for parsers, synthetic series for analysis rules)
- [ ] No new `unwrap`/`expect` in production code; `unsafe` only in `windows/ffi.rs`-style FFI modules, each block with a `SAFETY:` comment
- [ ] Unsupported or denied values stay `null` with a reason, never `0`
- [ ] No new network access, telemetry or data collection (see docs/privacy.md)
- [ ] No automatic actions: AnyRAM suggests, the user acts
- [ ] User-visible strings added to both `apps/desktop/src/i18n/en.ts` and `tr.ts`
- [ ] IPC changes: update `src/ipc/types.ts` and regenerate contract fixtures
      (`ANYRAM_UPDATE_CONTRACT=1 cargo test contract` in `apps/desktop/src-tauri`)
- [ ] CHANGELOG entry under "Unreleased"

## Platform-specific code

Gate it with `cfg(target_os = ...)` and keep parsers pure so they can be
tested on any OS (see `crates/anyram-platform/src/linux/parse.rs`, which is
compiled and tested everywhere). Cross-check compilation locally:

```sh
rustup target add x86_64-pc-windows-gnu aarch64-apple-darwin
cargo check -p anyram-platform --target x86_64-pc-windows-gnu --tests
cargo check -p anyram-platform --target aarch64-apple-darwin --tests
```

## Good first issues

- Add a Linux fixture from your distribution (`tests/fixtures/linux/`), anonymised
- Windows: read page file usage and report `swap_*`
- macOS: read compressor page count for `compressed_bytes`
- TUI: help overlay listing key bindings
- More Turkish/English wording reviews in the desktop UI
- Add another UI language (copy `en.ts`, the parity test tells you what is missing)

## Code of conduct

Participation is governed by [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md).
