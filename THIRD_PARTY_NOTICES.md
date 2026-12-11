# Third-party notices

AnyRAM is licensed under Apache-2.0 (see [LICENSE](LICENSE)). It is built on
open-source components that keep their own licenses. This file summarises
them; the authoritative license text ships inside each package (in the
`cargo` registry source or `node_modules`).

The summary is generated from `cargo metadata --locked` and the
`package.json` of each npm runtime dependency. Regenerate it whenever
`Cargo.lock` or `package-lock.json` changes; `cargo deny check licenses`
(see [`deny.toml`](deny.toml)) enforces the allow-list in CI.

## Rust: CLI and libraries (`Cargo.lock`, 164 third-party crates)

Direct dependencies: `clap`, `ctrlc`, `directories`, `libc`, `ratatui`
(with `crossterm`), `rusqlite` (bundles SQLite, public domain), `serde`,
`serde_json`, `sysinfo`, `thiserror`, `tracing`, `tracing-subscriber`,
`windows-sys` (Windows only).

| License expression | Crates |
|---|---|
| MIT OR Apache-2.0 (incl. spelling variants) | 105 |
| MIT | 45 |
| Zlib OR Apache-2.0 OR MIT | 4 |
| Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | 3 |
| Unlicense OR MIT | 2 |
| Apache-2.0 | 1 |
| Zlib | 1 |
| Apache-2.0 OR BSL-1.0 (`ryu`) | 1 |
| (MIT OR Apache-2.0) AND Unicode-3.0 | 1 |
| MPL-2.0 (`option-ext`, via `directories`) | 1 |

## Rust: desktop backend (`apps/desktop/src-tauri/Cargo.lock`, ~450 crates)

Adds Tauri 2 (`tauri`, `tauri-build`, `wry`, `tao`) and its platform
bindings (GTK/WebKitGTK on Linux, WebView2 on Windows, WKWebView on macOS).
Beyond the licenses listed above it includes Unicode-3.0 (ICU data crates),
BSD-3-Clause, ISC, 0BSD/CC0/MIT-0 alternatives, and MPL-2.0 for
`cssparser`, `cssparser-macros`, `dtoa-short`, `selectors` and `option-ext`.
MPL-2.0 is file-level copyleft: AnyRAM uses these crates unmodified; their
source is available from crates.io.

The system WebView (WebKitGTK, WebView2, WKWebView) is not distributed by
AnyRAM; it is provided by the operating system under its own terms.

## JavaScript: desktop UI runtime (`apps/desktop/package-lock.json`)

| Package | Version | License |
|---|---|---|
| react | 19.3.1 | MIT |
| react-dom | 19.3.1 | MIT |
| scheduler | 0.28.0 | MIT |
| @tauri-apps/api | 2.13.0 | Apache-2.0 OR MIT |

Build-only tooling (Vite, TypeScript, ESLint, Vitest, Testing Library,
jsdom, `@tauri-apps/cli`) is not shipped in the application bundle.
