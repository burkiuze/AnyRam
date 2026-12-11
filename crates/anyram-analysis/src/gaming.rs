//! Gaming Mode: before/after comparison of a user-chosen workload.
//!
//! AnyRAM only *measures and suggests*: it never closes applications,
//! changes priorities, stops services or clears caches, and it does not
//! promise FPS gains. Each capture records the conditions it was taken
//! under so comparisons can be judged honestly.

use crate::benchmark::{ComparisonRow, row};
use crate::recommend::closable_candidates;
use crate::stats::median;
use anyram_core::{OsFamily, PressureLevel, ProcessSample, time::UtcTime};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BackgroundProcess {
    pub pid: u32,
    pub start_time_ms: Option<i64>,
    pub name: String,
    pub rss_bytes: Option<u64>,
    pub cpu_percent: Option<f32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptureSystem {
    pub total_bytes: Option<u64>,
    pub available_min_bytes: Option<u64>,
    pub available_median_bytes: Option<u64>,
    pub used_median_bytes: Option<u64>,
    pub swap_used_max_bytes: Option<u64>,
    /// How many samples fell into each pressure level.
    pub pressure_levels: BTreeMap<String, u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkloadCapture {
    pub schema_version: String,
    pub kind: String,
    pub label: String,
    /// Process names that make up the workload (e.g. the game).
    pub workload: Vec<String>,
    pub captured_at: UtcTime,
    pub observation_secs: f64,
    pub interval_ms: u64,
    pub samples: usize,
    pub process_count: Option<u64>,
    pub system: CaptureSystem,
    /// Largest background applications the user could close themselves.
    pub background: Vec<BackgroundProcess>,
    pub workload_rss_bytes: Option<u64>,
    pub notes: Vec<String>,
}

/// Accumulates samples into a [`WorkloadCapture`].
#[derive(Debug, Default)]
pub struct CaptureBuilder {
    available: Vec<f64>,
    used: Vec<f64>,
    swap_max: Option<u64>,
    total: Option<u64>,
    levels: BTreeMap<String, u32>,
    last_processes: Vec<ProcessSample>,
    process_count: Option<u64>,
    first_t: Option<UtcTime>,
    last_t: Option<UtcTime>,
    n: usize,
}

impl CaptureBuilder {
    pub fn add(
        &mut self,
        snap: &anyram_core::SystemSnapshot,
        level: PressureLevel,
        processes: Option<&[ProcessSample]>,
    ) {
        self.n += 1;
        self.first_t.get_or_insert(snap.timestamp);
        self.last_t = Some(snap.timestamp);
        if let Some(v) = snap.available_bytes.value() {
            self.available.push(v as f64);
        }
        if let Some(v) = snap.used_estimate_bytes.value() {
            self.used.push(v as f64);
        }
        if let Some(v) = snap.swap_used_bytes.value() {
            self.swap_max = Some(self.swap_max.map_or(v, |m| m.max(v)));
        }
        self.total = snap.total_bytes.value().or(self.total);
        self.process_count = snap.process_count.or(self.process_count);
        *self.levels.entry(level.label().to_string()).or_default() += 1;
        if let Some(p) = processes {
            self.last_processes = p.to_vec();
        }
    }

    pub fn finish(
        self,
        label: &str,
        workload: &[String],
        interval_ms: u64,
        os: OsFamily,
        self_pid: u32,
    ) -> WorkloadCapture {
        let background = background_candidates(&self.last_processes, workload, os, self_pid, 10);
        let workload_rss = {
            let v: Vec<u64> = self
                .last_processes
                .iter()
                .filter(|p| workload.iter().any(|w| w.eq_ignore_ascii_case(&p.name)))
                .filter_map(|p| p.rss_bytes)
                .collect();
            (!v.is_empty()).then(|| v.iter().sum())
        };
        let mut notes = vec![
            "AnyRAM did not close, suspend or re-prioritise any process.".to_string(),
            "Free memory alone does not guarantee higher frame rates.".to_string(),
        ];
        if !workload.is_empty() && workload_rss.is_none() {
            notes.push("The workload process was not running during this capture.".into());
        }
        if workload_rss.is_some() {
            notes.push(
                "Workload memory is a sum of RSS values and may double-count shared pages.".into(),
            );
        }
        WorkloadCapture {
            schema_version: anyram_core::SCHEMA_VERSION.into(),
            kind: "workload_capture".into(),
            label: label.into(),
            workload: workload.to_vec(),
            captured_at: self.last_t.unwrap_or_else(UtcTime::now),
            observation_secs: match (self.first_t, self.last_t) {
                (Some(a), Some(b)) => b.millis_since(a) as f64 / 1000.0,
                _ => 0.0,
            },
            interval_ms,
            samples: self.n,
            process_count: self.process_count,
            system: CaptureSystem {
                total_bytes: self.total,
                available_min_bytes: self
                    .available
                    .iter()
                    .copied()
                    .reduce(f64::min)
                    .map(|v| v as u64),
                available_median_bytes: median(&self.available).map(|v| v as u64),
                used_median_bytes: median(&self.used).map(|v| v as u64),
                swap_used_max_bytes: self.swap_max,
                pressure_levels: self.levels,
            },
            background,
            workload_rss_bytes: workload_rss,
            notes,
        }
    }
}

/// Background applications the user could close before a workload,
/// largest first. Never includes protected/system processes, other users'
/// processes, the workload itself or AnyRAM.
pub fn background_candidates(
    processes: &[ProcessSample],
    workload: &[String],
    os: OsFamily,
    self_pid: u32,
    limit: usize,
) -> Vec<BackgroundProcess> {
    closable_candidates(processes, os, self_pid, workload)
        .into_iter()
        .take(limit)
        .map(|p| BackgroundProcess {
            pid: p.pid(),
            start_time_ms: p.identity.start_time_ms,
            name: p.name.clone(),
            rss_bytes: p.rss_bytes,
            cpu_percent: p.cpu_percent,
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptureComparison {
    pub schema_version: String,
    pub kind: String,
    pub before: String,
    pub after: String,
    pub rows: Vec<ComparisonRow>,
    pub caveats: Vec<String>,
}

pub fn compare_captures(before: &WorkloadCapture, after: &WorkloadCapture) -> CaptureComparison {
    let f = |v: Option<u64>| v.map(|x| x as f64);
    let rows = vec![
        row(
            "available_median",
            "bytes",
            f(before.system.available_median_bytes),
            f(after.system.available_median_bytes),
        ),
        row(
            "available_min",
            "bytes",
            f(before.system.available_min_bytes),
            f(after.system.available_min_bytes),
        ),
        row(
            "used_median",
            "bytes",
            f(before.system.used_median_bytes),
            f(after.system.used_median_bytes),
        ),
        row(
            "swap_used_max",
            "bytes",
            f(before.system.swap_used_max_bytes),
            f(after.system.swap_used_max_bytes),
        ),
        row(
            "workload_rss",
            "bytes",
            f(before.workload_rss_bytes),
            f(after.workload_rss_bytes),
        ),
        row(
            "process_count",
            "count",
            f(before.process_count),
            f(after.process_count),
        ),
    ];
    let mut caveats = vec!["Differences reflect everything that changed between captures, not only closed applications.".to_string()];
    if (before.observation_secs - after.observation_secs).abs()
        > before.observation_secs.max(1.0) * 0.25
    {
        caveats.push("Observation durations differ by more than 25%.".into());
    }
    if before.interval_ms != after.interval_ms {
        caveats.push("Sampling intervals differ.".into());
    }
    if before.workload != after.workload {
        caveats.push("The workload definition differs between captures.".into());
    }
    if before.system.total_bytes != after.system.total_bytes {
        caveats.push("Captures come from machines with different RAM.".into());
    }
    CaptureComparison {
        schema_version: anyram_core::SCHEMA_VERSION.into(),
        kind: "workload_comparison".into(),
        before: before.label.clone(),
        after: after.label.clone(),
        rows,
        caveats,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyram_core::metric::Metric;
    use anyram_core::units::GIB;
    use anyram_core::{ProcessIdentity, SystemSnapshot};

    fn proc(pid: u32, name: &str, rss: u64) -> ProcessSample {
        let mut p = ProcessSample::new(
            ProcessIdentity {
                pid,
                start_time_ms: Some(1),
            },
            name,
        );
        p.rss_bytes = Some(rss);
        p.owned_by_current_user = Some(true);
        p
    }

    fn capture(label: &str, avail: u64, game_running: bool) -> WorkloadCapture {
        let mut b = CaptureBuilder::default();
        let mut procs = vec![
            proc(1, "browser", 2 * GIB),
            proc(2, "chat", GIB),
            proc(3, "explorer.exe", GIB),
        ];
        if game_running {
            procs.push(proc(4, "game.exe", 6 * GIB));
        }
        for i in 0..5 {
            let mut s = SystemSnapshot::empty(UtcTime(i * 2000));
            s.total_bytes = Metric::exact(16 * GIB, "t");
            s.available_bytes = Metric::exact(avail, "t");
            s.derive_used_estimate();
            b.add(&s, PressureLevel::Normal, Some(&procs));
        }
        b.finish(
            label,
            &["game.exe".to_string()],
            2000,
            OsFamily::Windows,
            999,
        )
    }

    #[test]
    fn background_excludes_workload_and_protected() {
        let c = capture("before", 8 * GIB, true);
        let names: Vec<&str> = c.background.iter().map(|b| b.name.as_str()).collect();
        assert_eq!(names, vec!["browser", "chat"]);
        assert_eq!(c.workload_rss_bytes, Some(6 * GIB));
        assert_eq!(c.samples, 5);
        assert_eq!(c.observation_secs, 8.0);
        assert_eq!(c.system.pressure_levels.get("Normal"), Some(&5));
    }

    #[test]
    fn compare_reports_deltas_and_caveats() {
        let a = capture("before", 6 * GIB, false);
        let b = capture("after", 9 * GIB, true);
        let c = compare_captures(&a, &b);
        let r = c
            .rows
            .iter()
            .find(|r| r.metric == "available_median")
            .unwrap();
        assert_eq!(r.delta, Some(3.0 * GIB as f64));
        assert!(a.notes.iter().any(|n| n.contains("not running")));
        assert!(!c.caveats.is_empty());
    }
}
