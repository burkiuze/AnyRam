//! Synchronous SQLite store. Use [`crate::writer::StorageWriter`] to keep
//! writes off UI/sampling threads.

use crate::schema::{MIGRATIONS, latest};
use crate::{Result, StorageError};
use anyram_analysis::AlertEvent;
use anyram_analysis::export::{csv_num, csv_text};
use anyram_core::config::HistoryConfig;
use anyram_core::source::Sample;
use anyram_core::units::MIB;
use anyram_core::{PressureLevel, ProcessIdentity, time::UtcTime};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// One stored process point: `(ts_ms, growth metric bytes, rss bytes)`.
pub type ProcessPoint = (i64, Option<u64>, Option<u64>);

#[derive(Debug)]
pub struct Store {
    conn: Connection,
    path: Option<PathBuf>,
}

/// One raw system row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredSystemPoint {
    pub t: UtcTime,
    pub total: Option<u64>,
    pub available: Option<u64>,
    pub free: Option<u64>,
    pub cache: Option<u64>,
    pub used_estimate: Option<u64>,
    pub swap_total: Option<u64>,
    pub swap_used: Option<u64>,
    pub commit_used: Option<u64>,
    pub commit_limit: Option<u64>,
    pub psi_some10: Option<f64>,
    pub psi_full10: Option<f64>,
    pub pressure: Option<PressureLevel>,
    pub gap_before: bool,
}

/// One per-minute aggregate row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredMinute {
    pub minute: UtcTime,
    pub samples: u64,
    pub total: Option<u64>,
    pub available_min: Option<u64>,
    pub available_avg: Option<u64>,
    pub used_avg: Option<u64>,
    pub used_max: Option<u64>,
    pub cache_avg: Option<u64>,
    pub swap_used_max: Option<u64>,
    pub psi_some10_max: Option<f64>,
    pub pressure_max: Option<PressureLevel>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoreStats {
    pub path: Option<String>,
    pub schema_version: u32,
    pub system_samples: u64,
    pub system_minutes: u64,
    pub process_samples: u64,
    pub alerts: u64,
    pub gaps: u64,
    pub oldest: Option<UtcTime>,
    pub newest: Option<UtcTime>,
    /// Database file plus WAL, bytes.
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MaintenanceReport {
    pub minutes_written: u64,
    pub raw_system_deleted: u64,
    pub minutes_deleted: u64,
    pub process_deleted: u64,
    pub alerts_deleted: u64,
    pub quota_pruned: bool,
    pub size_bytes: u64,
}

fn level_to_i64(l: PressureLevel) -> i64 {
    i64::from(l.rank())
}

fn level_from_i64(v: Option<i64>) -> Option<PressureLevel> {
    Some(match v? {
        0 => PressureLevel::Unknown,
        1 => PressureLevel::Normal,
        2 => PressureLevel::Elevated,
        3 => PressureLevel::High,
        4 => PressureLevel::Critical,
        _ => return None,
    })
}

fn u(v: Option<u64>) -> Option<i64> {
    v.map(|x| i64::try_from(x).unwrap_or(i64::MAX))
}

fn back(v: Option<i64>) -> Option<u64> {
    v.and_then(|x| u64::try_from(x).ok())
}

impl Store {
    /// Open (creating if needed) the database at `path`. Runs an
    /// integrity check first; a damaged file is reported as
    /// [`StorageError::Corrupt`] and left untouched.
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let existed = path.exists();
        let conn = Connection::open(path)?;
        conn.busy_timeout(std::time::Duration::from_secs(2))?;
        if existed {
            let check: String = conn
                .query_row("PRAGMA quick_check", [], |r| r.get(0))
                .map_err(|e| StorageError::Corrupt(e.to_string()))?;
            if check != "ok" {
                return Err(StorageError::Corrupt(check));
            }
        } else {
            // Must be set before the first table is created.
            conn.execute_batch("PRAGMA auto_vacuum = INCREMENTAL;")?;
        }
        // WAL lets readers (UI, `anyram history`) work while the writer
        // inserts. Some filesystems refuse WAL; fall back silently.
        let mode: String = conn
            .query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))
            .unwrap_or_else(|_| "delete".into());
        tracing::debug!("sqlite journal mode: {mode}");
        conn.execute_batch("PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON;")?;
        let mut store = Self {
            conn,
            path: Some(path.to_path_buf()),
        };
        store.migrate()?;
        Ok(store)
    }

    /// A private in-memory database (history disabled on disk).
    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        let mut store = Self { conn, path: None };
        store.migrate()?;
        Ok(store)
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn schema_version(&self) -> Result<u32> {
        Ok(self
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))?)
    }

    fn migrate(&mut self) -> Result<()> {
        let current = self.schema_version()?;
        let supported = latest();
        if current > supported {
            return Err(StorageError::TooNew {
                found: current,
                supported,
            });
        }
        for (i, sql) in MIGRATIONS.iter().enumerate().skip(current as usize) {
            let tx = self.conn.transaction()?;
            tx.execute_batch(sql)?;
            tx.pragma_update(
                None,
                "user_version",
                i64::try_from(i + 1).unwrap_or(i64::MAX),
            )?;
            tx.execute(
                "INSERT OR REPLACE INTO meta(key, value) VALUES ('created_by', ?1)",
                [anyram_core::ANYRAM_VERSION],
            )?;
            tx.commit()?;
        }
        Ok(())
    }

    /// Insert samples (and the top `processes_per_sample` processes of
    /// each) in one transaction.
    pub fn insert_samples(
        &mut self,
        items: &[(Sample, Option<PressureLevel>)],
        processes_per_sample: usize,
    ) -> Result<()> {
        let tx = self.conn.transaction()?;
        for (s, level) in items {
            insert_sample(&tx, s, *level, processes_per_sample)?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn insert_alert(&mut self, e: &AlertEvent) -> Result<()> {
        self.conn.execute(
            "INSERT INTO alerts(ts_ms, from_level, to_level, explanation) VALUES (?1, ?2, ?3, ?4)",
            params![e.t.as_millis(), e.from.label(), e.to.label(), e.explanation],
        )?;
        Ok(())
    }

    /// Record a gap in the history (e.g. writes failed or collection paused).
    pub fn insert_gap(&mut self, t: UtcTime, reason: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO gaps(ts_ms, reason) VALUES (?1, ?2)",
            params![t.as_millis(), reason],
        )?;
        Ok(())
    }

    /// Raw system rows in `[from, to]`, ascending.
    pub fn system_range(&self, from: UtcTime, to: UtcTime) -> Result<Vec<StoredSystemPoint>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT ts_ms,total,available,free,cache,used_estimate,swap_total,swap_used,commit_used,commit_limit,psi_some10,psi_full10,pressure,gap_before
             FROM system_samples WHERE ts_ms BETWEEN ?1 AND ?2 ORDER BY ts_ms",
        )?;
        let rows = stmt.query_map(params![from.as_millis(), to.as_millis()], |r| {
            Ok(StoredSystemPoint {
                t: UtcTime(r.get(0)?),
                total: back(r.get(1)?),
                available: back(r.get(2)?),
                free: back(r.get(3)?),
                cache: back(r.get(4)?),
                used_estimate: back(r.get(5)?),
                swap_total: back(r.get(6)?),
                swap_used: back(r.get(7)?),
                commit_used: back(r.get(8)?),
                commit_limit: back(r.get(9)?),
                psi_some10: r.get(10)?,
                psi_full10: r.get(11)?,
                pressure: level_from_i64(r.get(12)?),
                gap_before: r.get::<_, i64>(13)? != 0,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Per-minute aggregates in `[from, to]`, ascending.
    pub fn minutes_range(&self, from: UtcTime, to: UtcTime) -> Result<Vec<StoredMinute>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT minute_ms,samples,total,available_min,available_avg,used_avg,used_max,cache_avg,swap_used_max,psi_some10_max,pressure_max
             FROM system_minutes WHERE minute_ms BETWEEN ?1 AND ?2 ORDER BY minute_ms",
        )?;
        let rows = stmt.query_map(params![from.as_millis(), to.as_millis()], |r| {
            Ok(StoredMinute {
                minute: UtcTime(r.get(0)?),
                samples: back(r.get(1)?).unwrap_or(0),
                total: back(r.get(2)?),
                available_min: back(r.get(3)?),
                available_avg: back(r.get(4)?),
                used_avg: back(r.get(5)?),
                used_max: back(r.get(6)?),
                cache_avg: back(r.get(7)?),
                swap_used_max: back(r.get(8)?),
                psi_some10_max: r.get(9)?,
                pressure_max: level_from_i64(r.get(10)?),
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Stored growth-metric series of one identity: `(ts_ms, growth, rss)`.
    pub fn process_series(&self, id: ProcessIdentity, from: UtcTime) -> Result<Vec<ProcessPoint>> {
        let Some(start) = id.start_time_ms else {
            return Ok(Vec::new()); // unverifiable identities are never stored
        };
        let mut stmt = self.conn.prepare_cached(
            "SELECT ts_ms, growth, rss FROM process_samples WHERE pid = ?1 AND start_time_ms = ?2 AND ts_ms >= ?3 ORDER BY ts_ms",
        )?;
        let rows = stmt.query_map(params![id.pid, start, from.as_millis()], |r| {
            Ok((r.get(0)?, back(r.get(1)?), back(r.get(2)?)))
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Distinct process identities with rows since `from`:
    /// `(identity, latest name, growth metric kind)`.
    pub fn process_identities_since(
        &self,
        from: UtcTime,
    ) -> Result<Vec<(ProcessIdentity, String, Option<String>)>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT pid, start_time_ms, MAX(name), MAX(growth_kind) FROM process_samples WHERE ts_ms >= ?1 GROUP BY pid, start_time_ms",
        )?;
        let rows = stmt.query_map([from.as_millis()], |r| {
            Ok((
                ProcessIdentity {
                    pid: r.get(0)?,
                    start_time_ms: Some(r.get(1)?),
                },
                r.get(2)?,
                r.get(3)?,
            ))
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn alerts_since(&self, from: UtcTime) -> Result<Vec<AlertEvent>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT ts_ms, from_level, to_level, explanation FROM alerts WHERE ts_ms >= ?1 ORDER BY ts_ms",
        )?;
        let parse = |s: String| match s.as_str() {
            "Normal" => PressureLevel::Normal,
            "Elevated" => PressureLevel::Elevated,
            "High" => PressureLevel::High,
            "Critical" => PressureLevel::Critical,
            _ => PressureLevel::Unknown,
        };
        let rows = stmt.query_map([from.as_millis()], |r| {
            Ok(AlertEvent {
                t: UtcTime(r.get(0)?),
                from: parse(r.get(1)?),
                to: parse(r.get(2)?),
                explanation: r.get(3)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn stats(&self) -> Result<StoreStats> {
        let count = |t: &str| -> Result<u64> {
            let n: i64 = self
                .conn
                .query_row(&format!("SELECT COUNT(*) FROM {t}"), [], |r| r.get(0))?;
            Ok(u64::try_from(n).unwrap_or(0))
        };
        let oldest: Option<i64> = self
            .conn
            .query_row(
                "SELECT MIN(t) FROM (SELECT MIN(ts_ms) AS t FROM system_samples UNION ALL SELECT MIN(minute_ms) FROM system_minutes)",
                [],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        let newest: Option<i64> = self
            .conn
            .query_row(
                "SELECT MAX(t) FROM (SELECT MAX(ts_ms) AS t FROM system_samples UNION ALL SELECT MAX(minute_ms) FROM system_minutes)",
                [],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        Ok(StoreStats {
            path: self.path.as_ref().map(|p| p.display().to_string()),
            schema_version: self.schema_version()?,
            system_samples: count("system_samples")?,
            system_minutes: count("system_minutes")?,
            process_samples: count("process_samples")?,
            alerts: count("alerts")?,
            gaps: count("gaps")?,
            oldest: oldest.map(UtcTime),
            newest: newest.map(UtcTime),
            size_bytes: self.size_bytes()?,
        })
    }

    /// Database pages in use plus the WAL file.
    pub fn size_bytes(&self) -> Result<u64> {
        let pages: i64 = self.conn.query_row("PRAGMA page_count", [], |r| r.get(0))?;
        let free: i64 = self
            .conn
            .query_row("PRAGMA freelist_count", [], |r| r.get(0))?;
        let page_size: i64 = self.conn.query_row("PRAGMA page_size", [], |r| r.get(0))?;
        let db = u64::try_from((pages - free).max(0) * page_size).unwrap_or(0);
        let wal = self
            .path
            .as_ref()
            .and_then(|p| {
                let mut w = p.clone().into_os_string();
                w.push("-wal");
                std::fs::metadata(PathBuf::from(w)).ok()
            })
            .map_or(0, |m| m.len());
        Ok(db + wal)
    }

    /// Downsample, apply retention and enforce the size quota.
    pub fn maintain(&mut self, now: UtcTime, cfg: &HistoryConfig) -> Result<MaintenanceReport> {
        let mut rep = MaintenanceReport::default();
        let hour = 3_600_000i64;
        let raw_cutoff = now.as_millis() - i64::from(cfg.raw_system_retention_hours) * hour;
        let minute_cutoff = now.as_millis() - i64::from(cfg.retention_days) * 24 * hour;
        let proc_cutoff = now.as_millis() - i64::from(cfg.process_retention_hours) * hour;
        let tx = self.conn.transaction()?;
        rep.minutes_written = downsample(&tx, raw_cutoff)?;
        rep.raw_system_deleted =
            changes(tx.execute("DELETE FROM system_samples WHERE ts_ms < ?1", [raw_cutoff])?);
        rep.minutes_deleted = changes(tx.execute(
            "DELETE FROM system_minutes WHERE minute_ms < ?1",
            [minute_cutoff],
        )?);
        rep.process_deleted = changes(tx.execute(
            "DELETE FROM process_samples WHERE ts_ms < ?1",
            [proc_cutoff],
        )?);
        rep.alerts_deleted =
            changes(tx.execute("DELETE FROM alerts WHERE ts_ms < ?1", [minute_cutoff])?);
        tx.execute("DELETE FROM gaps WHERE ts_ms < ?1", [minute_cutoff])?;
        tx.commit()?;

        // Quota: drop the oldest data first, process rows before system rows.
        let quota = u64::from(cfg.quota_mib) * MIB;
        self.checkpoint();
        let mut rounds = 0;
        while self.size_bytes()? > quota && rounds < 20 {
            rounds += 1;
            rep.quota_pruned = true;
            let tx = self.conn.transaction()?;
            let deleted = prune_oldest_fraction(&tx, "process_samples", "ts_ms", 0.25)?
                + if rounds > 2 {
                    prune_oldest_fraction(&tx, "system_samples", "ts_ms", 0.25)?
                } else {
                    0
                }
                + if rounds > 4 {
                    prune_oldest_fraction(&tx, "system_minutes", "minute_ms", 0.25)?
                } else {
                    0
                };
            tx.commit()?;
            self.conn.execute_batch("PRAGMA incremental_vacuum;")?;
            self.checkpoint();
            if deleted == 0 {
                break;
            }
        }
        self.conn.execute_batch("PRAGMA incremental_vacuum;")?;
        rep.size_bytes = self.size_bytes()?;
        Ok(rep)
    }

    fn checkpoint(&self) {
        if self.path.is_some()
            && let Err(e) = self.conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
        {
            tracing::debug!("wal checkpoint failed: {e}");
        }
    }

    /// Delete all history (explicit user action). Configuration is kept.
    pub fn delete_all(&mut self) -> Result<()> {
        let tx = self.conn.transaction()?;
        for t in [
            "system_samples",
            "system_minutes",
            "process_samples",
            "alerts",
            "gaps",
        ] {
            tx.execute(&format!("DELETE FROM {t}"), [])?;
        }
        tx.commit()?;
        self.conn.execute_batch("PRAGMA incremental_vacuum;")?;
        self.checkpoint();
        Ok(())
    }

    /// Export everything as one JSON document.
    pub fn export_json(&self) -> Result<serde_json::Value> {
        let from = UtcTime(i64::MIN / 2);
        let to = UtcTime(i64::MAX / 2);
        let mut stmt = self.conn.prepare(
            "SELECT ts_ms,pid,start_time_ms,name,rss,growth,growth_kind,cpu FROM process_samples ORDER BY ts_ms",
        )?;
        let procs: Vec<serde_json::Value> = stmt
            .query_map([], |r| {
                Ok(serde_json::json!({
                    "t": UtcTime(r.get(0)?),
                    "pid": r.get::<_, i64>(1)?,
                    "start_time_ms": r.get::<_, i64>(2)?,
                    "name": r.get::<_, String>(3)?,
                    "rss_bytes": back(r.get(4)?),
                    "growth_metric_bytes": back(r.get(5)?),
                    "growth_metric": r.get::<_, Option<String>>(6)?,
                    "cpu_percent": r.get::<_, Option<f64>>(7)?,
                }))
            })?
            .collect::<std::result::Result<_, _>>()?;
        Ok(serde_json::json!({
            "schema_version": anyram_core::SCHEMA_VERSION,
            "kind": "history_export",
            "generated_at": UtcTime::now(),
            "warning": "Contains process names and memory usage of this computer. Share with care.",
            "system_samples": self.system_range(from, to)?,
            "system_minutes": self.minutes_range(from, to)?,
            "process_samples": procs,
            "alerts": self.alerts_since(from)?,
        }))
    }

    /// Export raw system rows and process rows as CSV text.
    pub fn export_csv(&self) -> Result<(String, String)> {
        let from = UtcTime(i64::MIN / 2);
        let to = UtcTime(i64::MAX / 2);
        let mut sys = String::from(
            "timestamp,total_bytes,available_bytes,free_bytes,cache_bytes,used_estimate_bytes,swap_total_bytes,swap_used_bytes,commit_used_bytes,commit_limit_bytes,psi_some_avg10,psi_full_avg10,pressure,gap_before\n",
        );
        for p in self.system_range(from, to)? {
            sys.push_str(&format!(
                "{},{},{},{},{},{},{},{},{},{},{},{},{},{}\n",
                p.t,
                csv_num(p.total),
                csv_num(p.available),
                csv_num(p.free),
                csv_num(p.cache),
                csv_num(p.used_estimate),
                csv_num(p.swap_total),
                csv_num(p.swap_used),
                csv_num(p.commit_used),
                csv_num(p.commit_limit),
                csv_num(p.psi_some10),
                csv_num(p.psi_full10),
                p.pressure.map(|l| l.label()).unwrap_or(""),
                p.gap_before
            ));
        }
        let mut procs = String::from(
            "timestamp,pid,start_time_ms,name,rss_bytes,growth_metric_bytes,growth_metric,cpu_percent\n",
        );
        let mut stmt = self.conn.prepare(
            "SELECT ts_ms,pid,start_time_ms,name,rss,growth,growth_kind,cpu FROM process_samples ORDER BY ts_ms",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let name: String = r.get(3)?;
            let kind: Option<String> = r.get(6)?;
            procs.push_str(&format!(
                "{},{},{},{},{},{},{},{}\n",
                UtcTime(r.get(0)?),
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
                csv_text(&name),
                csv_num(back(r.get(4)?)),
                csv_num(back(r.get(5)?)),
                csv_text(kind.as_deref().unwrap_or("")),
                csv_num(r.get::<_, Option<f64>>(7)?)
            ));
        }
        Ok((sys, procs))
    }
}

fn changes(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

fn insert_sample(
    tx: &Transaction<'_>,
    s: &Sample,
    level: Option<PressureLevel>,
    top_n: usize,
) -> Result<()> {
    let sys = &s.system;
    let psi = sys.psi.value();
    tx.prepare_cached(
        "INSERT OR REPLACE INTO system_samples
         (ts_ms,total,available,free,cache,used_estimate,swap_total,swap_used,commit_used,commit_limit,psi_some10,psi_full10,pressure,gap_before)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",
    )?
    .execute(params![
        sys.timestamp.as_millis(),
        u(sys.total_bytes.value()),
        u(sys.available_bytes.value()),
        u(sys.free_bytes.value()),
        u(sys.cache_bytes.value()),
        u(sys.used_estimate_bytes.value()),
        u(sys.swap_total_bytes.value()),
        u(sys.swap_used_bytes.value()),
        u(sys.commit_used_bytes.value()),
        u(sys.commit_limit_bytes.value()),
        psi.map(|p| p.some_avg10),
        psi.and_then(|p| p.full_avg10),
        level.map(level_to_i64),
        i64::from(s.gap_before),
    ])?;
    if let Some(procs) = &s.processes {
        let mut v: Vec<_> = procs
            .iter()
            .filter(|p| p.identity.start_time_ms.is_some())
            .collect();
        v.sort_by_key(|p| std::cmp::Reverse(p.memory_for_sort()));
        let mut stmt = tx.prepare_cached(
            "INSERT INTO process_samples (ts_ms,pid,start_time_ms,name,rss,growth,growth_kind,cpu) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
        )?;
        for p in v.into_iter().take(top_n) {
            let growth = p.growth_metric();
            stmt.execute(params![
                sys.timestamp.as_millis(),
                p.pid(),
                p.identity.start_time_ms,
                p.name,
                u(p.rss_bytes),
                u(growth.map(|g| g.1)),
                growth.map(|g| serde_json::to_value(g.0)
                    .ok()
                    .and_then(|v| v.as_str().map(str::to_string))),
                p.cpu_percent.map(f64::from),
            ])?;
        }
    }
    Ok(())
}

/// Aggregate raw rows older than `cutoff` into per-minute rows (merging
/// with any existing aggregate of the same minute).
fn downsample(tx: &Transaction<'_>, cutoff: i64) -> Result<u64> {
    let n = tx.execute(
        "INSERT INTO system_minutes
            (minute_ms,samples,total,available_min,available_avg,used_avg,used_max,cache_avg,swap_used_max,psi_some10_max,pressure_max)
         SELECT (ts_ms / 60000) * 60000 AS m, COUNT(*), MAX(total), MIN(available), CAST(AVG(available) AS INTEGER),
                CAST(AVG(used_estimate) AS INTEGER), MAX(used_estimate), CAST(AVG(cache) AS INTEGER), MAX(swap_used),
                MAX(psi_some10), MAX(pressure)
         FROM system_samples WHERE ts_ms < ?1 GROUP BY m
         ON CONFLICT(minute_ms) DO UPDATE SET
            available_min = MIN(COALESCE(available_min, excluded.available_min), COALESCE(excluded.available_min, available_min)),
            used_max = MAX(COALESCE(used_max, excluded.used_max), COALESCE(excluded.used_max, used_max)),
            swap_used_max = MAX(COALESCE(swap_used_max, excluded.swap_used_max), COALESCE(excluded.swap_used_max, swap_used_max)),
            psi_some10_max = MAX(COALESCE(psi_some10_max, excluded.psi_some10_max), COALESCE(excluded.psi_some10_max, psi_some10_max)),
            pressure_max = MAX(COALESCE(pressure_max, excluded.pressure_max), COALESCE(excluded.pressure_max, pressure_max)),
            available_avg = (COALESCE(available_avg, 0) * samples + COALESCE(excluded.available_avg, 0) * excluded.samples) / (samples + excluded.samples),
            used_avg = (COALESCE(used_avg, 0) * samples + COALESCE(excluded.used_avg, 0) * excluded.samples) / (samples + excluded.samples),
            cache_avg = (COALESCE(cache_avg, 0) * samples + COALESCE(excluded.cache_avg, 0) * excluded.samples) / (samples + excluded.samples),
            samples = samples + excluded.samples",
        [cutoff],
    )?;
    Ok(changes(n))
}

fn prune_oldest_fraction(
    tx: &Transaction<'_>,
    table: &str,
    col: &str,
    fraction: f64,
) -> Result<u64> {
    let n: i64 = tx.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))?;
    if n == 0 {
        return Ok(0);
    }
    let k = ((n as f64 * fraction).ceil() as i64).max(1);
    let cut: Option<i64> = tx
        .query_row(
            &format!("SELECT {col} FROM {table} ORDER BY {col} LIMIT 1 OFFSET ?1"),
            [k - 1],
            |r| r.get(0),
        )
        .optional()?;
    match cut {
        Some(c) => Ok(changes(
            tx.execute(&format!("DELETE FROM {table} WHERE {col} <= ?1"), [c])?,
        )),
        None => Ok(0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyram_core::metric::Metric;
    use anyram_core::units::GIB;
    use anyram_core::{ProcessSample, SystemSnapshot};

    fn sample(t: i64, avail: u64, n_procs: u32) -> Sample {
        let mut s = SystemSnapshot::empty(UtcTime(t));
        s.total_bytes = Metric::exact(16 * GIB, "t");
        s.available_bytes = Metric::exact(avail, "t");
        s.derive_used_estimate();
        let procs = (0..n_procs)
            .map(|i| {
                let mut p = ProcessSample::new(
                    ProcessIdentity {
                        pid: i,
                        start_time_ms: Some(1),
                    },
                    format!("p{i}"),
                );
                p.rss_bytes = Some(u64::from(i) * 1000);
                p
            })
            .collect();
        Sample {
            seq: 0,
            system: s,
            processes: Some(procs),
            self_usage: None,
            gap_before: false,
            collect_micros: 0,
        }
    }

    fn temp_db(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("anyram-store-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("history.db")
    }

    #[test]
    fn migration_creates_schema_and_is_idempotent() {
        let path = temp_db("migrate");
        let s = Store::open(&path).unwrap();
        assert_eq!(s.schema_version().unwrap(), latest());
        drop(s);
        let s = Store::open(&path).unwrap();
        assert_eq!(s.schema_version().unwrap(), latest());
        let mode: String = s
            .conn
            .query_row("PRAGMA journal_mode", [], |r| r.get(0))
            .unwrap();
        assert_eq!(mode, "wal");
        drop(s); // Windows cannot delete an open database
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn newer_schema_is_refused_not_overwritten() {
        let path = temp_db("toonew");
        {
            let s = Store::open(&path).unwrap();
            s.conn.pragma_update(None, "user_version", 99).unwrap();
        }
        assert!(matches!(
            Store::open(&path),
            Err(StorageError::TooNew { found: 99, .. })
        ));
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn corrupt_file_is_reported_and_kept() {
        let path = temp_db("corrupt");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            b"this is not a sqlite database at all, just garbage bytes......",
        )
        .unwrap();
        let before = std::fs::read(&path).unwrap();
        assert!(Store::open(&path).is_err());
        assert_eq!(
            std::fs::read(&path).unwrap(),
            before,
            "user data must not be deleted"
        );
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn insert_and_query_with_top_n() {
        let mut s = Store::open_in_memory().unwrap();
        let items: Vec<_> = (0..10)
            .map(|i| (sample(i * 2000, 8 * GIB, 100), Some(PressureLevel::Normal)))
            .collect();
        s.insert_samples(&items, 5).unwrap();
        let st = s.stats().unwrap();
        assert_eq!(st.system_samples, 10);
        assert_eq!(st.process_samples, 50);
        let pts = s.system_range(UtcTime(0), UtcTime(100_000)).unwrap();
        assert_eq!(pts.len(), 10);
        assert_eq!(pts[0].pressure, Some(PressureLevel::Normal));
        assert_eq!(pts[0].used_estimate, Some(8 * GIB));
        let series = s
            .process_series(
                ProcessIdentity {
                    pid: 99,
                    start_time_ms: Some(1),
                },
                UtcTime(0),
            )
            .unwrap();
        assert_eq!(series.len(), 10, "largest processes are kept");
        assert!(
            s.process_series(
                ProcessIdentity {
                    pid: 0,
                    start_time_ms: Some(1)
                },
                UtcTime(0)
            )
            .unwrap()
            .is_empty()
        );
    }

    #[test]
    fn retention_downsamples_and_deletes() {
        let mut s = Store::open_in_memory().unwrap();
        let day = 86_400_000i64;
        let now = UtcTime(10 * day);
        // 3 minutes of 2 s samples two days ago, plus recent rows.
        let old: Vec<_> = (0..90)
            .map(|i| (sample(8 * day + i * 2000, GIB + i as u64, 2), None))
            .collect();
        let ancient: Vec<_> = (0..10).map(|i| (sample(i * 2000, GIB, 2), None)).collect();
        let recent: Vec<_> = (0..10)
            .map(|i| (sample(10 * day - 60_000 + i * 2000, GIB, 2), None))
            .collect();
        s.insert_samples(&old, 2).unwrap();
        s.insert_samples(&ancient, 2).unwrap();
        s.insert_samples(&recent, 2).unwrap();
        let rep = s.maintain(now, &HistoryConfig::default()).unwrap();
        assert_eq!(rep.raw_system_deleted, 100);
        let st = s.stats().unwrap();
        assert_eq!(st.system_samples, 10, "only the last 24 h stay raw");
        assert_eq!(
            st.system_minutes, 3,
            "8-day-old minute deleted, 3 minutes kept"
        );
        assert_eq!(st.process_samples, 20);
        let mins = s.minutes_range(UtcTime(0), now).unwrap();
        assert_eq!(mins.iter().map(|m| m.samples).sum::<u64>(), 90);
        assert_eq!(mins[0].available_min, Some(GIB));
        // Running maintenance again is a no-op.
        let rep2 = s.maintain(now, &HistoryConfig::default()).unwrap();
        assert_eq!(rep2.raw_system_deleted, 0);
    }

    #[test]
    fn quota_prunes_oldest_first() {
        let path = temp_db("quota");
        let mut s = Store::open(&path).unwrap();
        let cfg = HistoryConfig {
            quota_mib: 8,
            processes_per_sample: 200,
            ..HistoryConfig::default()
        };
        let now = UtcTime(1_000_000_000);
        for chunk in 0..30 {
            let items: Vec<_> = (0..50)
                .map(|i| {
                    (
                        sample(
                            now.as_millis() - 3_600_000 + (chunk * 50 + i) * 1000,
                            GIB,
                            200,
                        ),
                        None,
                    )
                })
                .collect();
            s.insert_samples(&items, 200).unwrap();
        }
        let before = s.stats().unwrap();
        assert!(
            before.size_bytes > 8 * MIB,
            "test needs data above the quota"
        );
        let rep = s.maintain(now, &cfg).unwrap();
        assert!(rep.quota_pruned);
        assert!(rep.size_bytes <= 8 * MIB, "{}", rep.size_bytes);
        let after = s.stats().unwrap();
        assert!(after.process_samples < before.process_samples);
        assert_eq!(after.newest, before.newest, "newest data is kept");
        drop(s); // Windows cannot delete an open database
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn delete_all_and_exports() {
        let mut s = Store::open_in_memory().unwrap();
        let mut smp = sample(1000, GIB, 1);
        if let Some(p) = smp.processes.as_mut() {
            p[0].name = "=HYPERLINK(\"x\")".into();
        }
        s.insert_samples(&[(smp, Some(PressureLevel::High))], 5)
            .unwrap();
        s.insert_alert(&AlertEvent {
            t: UtcTime(1000),
            from: PressureLevel::Normal,
            to: PressureLevel::High,
            explanation: "x".into(),
        })
        .unwrap();
        let (sys_csv, proc_csv) = s.export_csv().unwrap();
        assert_eq!(sys_csv.lines().count(), 2);
        assert!(
            proc_csv.contains("\"'=HYPERLINK(\"\"x\"\")\""),
            "{proc_csv}"
        );
        let json = s.export_json().unwrap();
        assert_eq!(json["alerts"].as_array().unwrap().len(), 1);
        assert!(
            json["warning"]
                .as_str()
                .unwrap()
                .contains("Share with care")
        );
        s.delete_all().unwrap();
        let st = s.stats().unwrap();
        assert_eq!(st.system_samples + st.process_samples + st.alerts, 0);
    }
}
