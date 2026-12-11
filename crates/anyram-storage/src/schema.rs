//! Schema migrations. Each entry upgrades from version `i` to `i + 1`.
//! Never edit a released migration; append a new one.

pub(crate) const MIGRATIONS: &[&str] = &[
    // 0 -> 1
    r#"
    CREATE TABLE meta (
        key   TEXT PRIMARY KEY,
        value TEXT NOT NULL
    );
    CREATE TABLE system_samples (
        ts_ms         INTEGER PRIMARY KEY,
        total         INTEGER,
        available     INTEGER,
        free          INTEGER,
        cache         INTEGER,
        used_estimate INTEGER,
        swap_total    INTEGER,
        swap_used     INTEGER,
        commit_used   INTEGER,
        commit_limit  INTEGER,
        psi_some10    REAL,
        psi_full10    REAL,
        pressure      INTEGER,
        gap_before    INTEGER NOT NULL DEFAULT 0
    );
    CREATE TABLE system_minutes (
        minute_ms      INTEGER PRIMARY KEY,
        samples        INTEGER NOT NULL,
        total          INTEGER,
        available_min  INTEGER,
        available_avg  INTEGER,
        used_avg       INTEGER,
        used_max       INTEGER,
        cache_avg      INTEGER,
        swap_used_max  INTEGER,
        psi_some10_max REAL,
        pressure_max   INTEGER
    );
    CREATE TABLE process_samples (
        ts_ms         INTEGER NOT NULL,
        pid           INTEGER NOT NULL,
        start_time_ms INTEGER NOT NULL,
        name          TEXT NOT NULL,
        rss           INTEGER,
        growth        INTEGER,
        growth_kind   TEXT,
        cpu           REAL
    );
    CREATE INDEX idx_process_ts ON process_samples (ts_ms);
    CREATE INDEX idx_process_identity ON process_samples (pid, start_time_ms, ts_ms);
    CREATE TABLE alerts (
        ts_ms       INTEGER NOT NULL,
        from_level  TEXT NOT NULL,
        to_level    TEXT NOT NULL,
        explanation TEXT NOT NULL
    );
    CREATE INDEX idx_alerts_ts ON alerts (ts_ms);
    CREATE TABLE gaps (
        ts_ms  INTEGER NOT NULL,
        reason TEXT NOT NULL
    );
    CREATE INDEX idx_gaps_ts ON gaps (ts_ms);
    "#,
];

pub(crate) fn latest() -> u32 {
    u32::try_from(MIGRATIONS.len()).unwrap_or(u32::MAX)
}
