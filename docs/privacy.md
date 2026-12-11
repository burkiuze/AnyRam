# Privacy

AnyRAM is designed to be useful without ever leaving your computer.

## What is collected

| Data | Collected | Stored in history |
|---|---|---|
| System memory figures (total, available, cache, swap, commit, PSI, …) | yes | yes (raw for 24 h, then per-minute aggregates for 7 days) |
| Process ID, start time, name | yes | yes, for the 50 largest processes per sample, 24 h |
| Process memory and CPU figures | yes | RSS, growth metric, CPU (24 h) |
| Pressure changes (alerts) and sampling gaps | yes | yes (7 days) |
| Command lines, full executable paths, user names, environment variables, file contents, window titles | **no** | **no** |

Where the platform allows, process ownership is determined by comparing
numeric user IDs with the current user's; user names are never stored.

## Where it is stored

`history.db` (SQLite, WAL mode) and `config.json` in the OS application
directories (via the `directories` crate, project name `AnyRAM`):

- Linux: `~/.local/share/AnyRAM/` and `~/.config/AnyRAM/` (XDG variables respected)
- Windows: `%APPDATA%\AnyRAM\` (data under `data`, config under `config`)
- macOS: `~/Library/Application Support/AnyRAM/`

`ANYRAM_DATA_DIR` and `ANYRAM_CONFIG_DIR` override both locations;
`anyram config path` prints them.

## Limits and control

- Retention (`history.retention_days`, default 7) and a disk quota
  (`history.quota_mib`, default 100 MiB, including the WAL file). When the
  quota is exceeded the oldest process rows are pruned first.
- Turn history off: `history.enabled = false` (CLI config) or the Settings
  page. The CLI only records with `anyram monitor --record`.
- Pause collection: Pause button in the desktop app.
- Delete: `anyram history delete --yes` or Settings → Delete all history.
- Export: `anyram history export` or Settings → Export. Exports are explicit
  user actions and contain process names. CSV text fields that start with
  `=`, `+`, `-`, `@`, tab or carriage return are prefixed with `'` to prevent
  formula injection in spreadsheet software.

## Network

None. AnyRAM makes no network requests: no telemetry, crash reporting,
analytics, update checks or font/CDN downloads. The desktop app's Content
Security Policy only allows local resources and Tauri IPC.

## Failure behaviour

If the database is corrupt, locked or the disk is full, AnyRAM keeps
monitoring live, shows that history is not being saved and records lost
samples. It never deletes or overwrites a database it cannot read; a
database with a newer schema version is refused, not migrated backwards.
