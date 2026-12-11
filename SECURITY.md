# Security policy

## Supported versions

AnyRAM has not had a release yet. Security fixes go to the `main` branch.

## Reporting a vulnerability

Please report vulnerabilities **privately** through GitHub's
“Report a vulnerability” button (Security → Advisories) on this
repository. Do not open a public issue for security problems.

There is no dedicated security e-mail address at the moment; we will not
invent one. If private reporting is unavailable, open a public issue that
only asks the maintainers for a private contact channel, without details.

Please include the AnyRAM version or commit, your OS, steps to reproduce
and the impact you expect. We aim to acknowledge reports within a week.

## Security model (short)

- AnyRAM runs with the user's privileges and never requests elevation.
- It never terminates processes, changes priorities, clears caches or
  edits system settings. The only process-related write action is the CLI
  benchmark launching a command the user typed, executed as executable +
  argv (no shell), and `--kill-on-timeout` for that child only.
- No network access. The desktop app's CSP allows only local resources;
  its capability file grants only AnyRAM's own commands and event listening
  (no shell, filesystem, HTTP or opener plugins).
- Files read from the user (report comparison) are parsed as strict JSON
  with a size limit.
- `unsafe` code is limited to the Windows FFI module, with RAII handles and
  `SAFETY:` comments.
