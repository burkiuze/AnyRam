# ADR 0001: Keep the Apache-2.0 license

- Status: accepted
- Date: 2026-12-11

## Context

The engineering brief asked for the MIT license with a placeholder
copyright holder. The repository already contained an Apache License 2.0
`LICENSE` file, added by the repository owner in the initial commit.

## Decision

Keep Apache-2.0. Changing the license chosen by the owner is the owner's
decision, not an implementation detail. Apache-2.0 is permissive like MIT
and adds an explicit patent grant. All crate manifests and the desktop
bundle declare `Apache-2.0`.

## Consequences

- Contributions are accepted under Apache-2.0 (section 5 of the license).
- Third-party dependencies must be compatible with Apache-2.0
  distribution; `deny.toml` lists the allowed licenses.
- If the owner prefers MIT (or dual MIT/Apache-2.0, common in Rust), this
  ADR is superseded and the `license` fields plus `LICENSE` change together.
