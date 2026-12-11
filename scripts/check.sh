#!/usr/bin/env bash
# Run every check CI runs. Usage: scripts/check.sh [--no-desktop]
set -euo pipefail
cd "$(dirname "$0")/.."

echo "== Rust workspace"
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

if [[ "${1:-}" == "--no-desktop" ]]; then exit 0; fi

echo "== Desktop frontend"
(cd apps/desktop && npm ci && npm run lint && npm run typecheck && npm test && npm run build)

echo "== Desktop backend"
(cd apps/desktop/src-tauri && cargo fmt -- --check && cargo clippy --all-targets -- -D warnings && cargo test)
