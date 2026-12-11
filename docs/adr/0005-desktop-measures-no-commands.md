# ADR 0005: The desktop app measures existing processes only

- Status: accepted
- Date: 2026-12-11

## Decision

Developer Mode in the desktop app can watch and benchmark a process that is
already running. Launching a command to benchmark it is available only in
the CLI (`anyram benchmark -- program args`, executed as executable + argv,
never through a shell).

## Why

Launching arbitrary executables from the WebView would require exposing a
process-spawning capability to the UI layer. Keeping it out of the desktop
app keeps the IPC surface small: no command can start programs, kill
processes or touch the filesystem beyond writing exports to the user's
Downloads folder. When a measurement's time is up AnyRAM only stops
measuring; terminating a process is never done by the desktop app, and in
the CLI only with the explicit `--kill-on-timeout` flag for a process
AnyRAM itself launched.
