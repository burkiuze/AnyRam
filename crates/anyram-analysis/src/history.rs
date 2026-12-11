//! Bounded in-memory history of system and per-process samples.
//!
//! Process series are keyed by full [`ProcessIdentity`] (PID + start
//! time), so a restarted process or a reused PID always starts a new
//! series. Processes whose start time could not be read are not tracked.

use anyram_core::ring::RingBuffer;
use anyram_core::{
    ProcessIdentity, ProcessMetricKind, ProcessSample, SystemSnapshot, time::UtcTime,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};

/// Compact system point for charts and projections.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SystemPoint {
    pub t: UtcTime,
    pub total: Option<u64>,
    pub available: Option<u64>,
    pub used_estimate: Option<u64>,
    pub cache: Option<u64>,
    pub swap_used: Option<u64>,
    /// `true` when this point follows a sampling gap.
    pub gap_before: bool,
}

impl SystemPoint {
    pub fn from_snapshot(s: &SystemSnapshot, gap_before: bool) -> Self {
        Self {
            t: s.timestamp,
            total: s.total_bytes.value(),
            available: s.available_bytes.value(),
            used_estimate: s.used_estimate_bytes.value(),
            cache: s.cache_bytes.value(),
            swap_used: s.swap_used_bytes.value(),
            gap_before,
        }
    }
}

/// Ring buffer of system points (default: 1 h at 2 s = 1800 points).
#[derive(Debug, Clone)]
pub struct SystemHistory {
    points: RingBuffer<SystemPoint>,
}

impl SystemHistory {
    pub fn new(capacity: usize) -> Self {
        Self {
            points: RingBuffer::new(capacity),
        }
    }

    pub fn push(&mut self, p: SystemPoint) {
        // Ignore samples whose wall clock went backwards (clock change);
        // they would corrupt time-based fits.
        if self.points.last().is_some_and(|last| p.t <= last.t) {
            return;
        }
        self.points.push(p);
    }

    pub fn len(&self) -> usize {
        self.points.len()
    }

    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &SystemPoint> {
        self.points.iter()
    }

    /// Points no older than `window_ms` before the latest point.
    pub fn window(&self, window_ms: i64) -> Vec<SystemPoint> {
        let Some(last) = self.points.last() else {
            return Vec::new();
        };
        let from = last.t.add_millis(-window_ms);
        self.points
            .iter()
            .filter(|p| p.t >= from)
            .copied()
            .collect()
    }
}

/// History of one process identity.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessSeries {
    pub identity: ProcessIdentity,
    pub name: String,
    pub metric: ProcessMetricKind,
    /// `(timestamp ms, bytes)`, ascending in time.
    pub points: VecDeque<(i64, u64)>,
    /// Number of sampling gaps observed while tracking.
    pub gaps: u32,
    pub last_seen: UtcTime,
    /// Latest resident memory, for eviction ordering.
    pub latest_rss: u64,
}

impl ProcessSeries {
    pub fn duration_ms(&self) -> i64 {
        match (self.points.front(), self.points.back()) {
            (Some(a), Some(b)) => b.0 - a.0,
            _ => 0,
        }
    }

    /// Process age at the first point, if the start time is known.
    pub fn start_time_ms(&self) -> Option<i64> {
        self.identity.start_time_ms
    }

    fn push(&mut self, t: i64, v: u64, cap: usize) {
        if self.points.back().is_some_and(|(lt, _)| t <= *lt) {
            return;
        }
        if self.points.len() >= cap {
            // Halve the density of the older half: the series keeps its
            // full time span at lower resolution instead of forgetting the
            // start, which is what growth detection needs.
            let half = self.points.len() / 2;
            let mut kept: VecDeque<(i64, u64)> = VecDeque::with_capacity(cap);
            for (i, p) in self.points.iter().enumerate() {
                if i >= half || i % 2 == 0 {
                    kept.push_back(*p);
                }
            }
            self.points = kept;
        }
        self.points.push_back((t, v));
    }
}

/// Bounded per-process history.
#[derive(Debug, Clone)]
pub struct ProcessHistory {
    series: HashMap<ProcessIdentity, ProcessSeries>,
    max_series: usize,
    max_points: usize,
    /// Series not seen for this long are dropped.
    forget_after_ms: i64,
    pub untracked_unverifiable: usize,
}

impl Default for ProcessHistory {
    fn default() -> Self {
        Self::new(150, 900, 10 * 60 * 1000)
    }
}

impl ProcessHistory {
    pub fn new(max_series: usize, max_points: usize, forget_after_ms: i64) -> Self {
        Self {
            series: HashMap::new(),
            max_series: max_series.max(1),
            max_points: max_points.max(16),
            forget_after_ms,
            untracked_unverifiable: 0,
        }
    }

    pub fn ingest(&mut self, t: UtcTime, processes: &[ProcessSample], gap_before: bool) {
        let mut unverifiable = 0;
        for p in processes {
            if !p.identity.is_verifiable() {
                unverifiable += 1;
                continue;
            }
            let Some((kind, value)) = p.growth_metric() else {
                continue;
            };
            let cap = self.max_points;
            let entry = self
                .series
                .entry(p.identity)
                .or_insert_with(|| ProcessSeries {
                    identity: p.identity,
                    name: p.name.clone(),
                    metric: kind,
                    points: VecDeque::new(),
                    gaps: 0,
                    last_seen: t,
                    latest_rss: 0,
                });
            if entry.metric != kind {
                // The metric changed (e.g. access was lost): values are not
                // comparable, start over.
                entry.points.clear();
                entry.metric = kind;
                entry.gaps = 0;
            }
            if gap_before && !entry.points.is_empty() {
                entry.gaps += 1;
            }
            entry.last_seen = t;
            entry.latest_rss = p.memory_for_sort();
            entry.push(t.as_millis(), value, cap);
        }
        self.untracked_unverifiable = unverifiable;
        let cutoff = t.add_millis(-self.forget_after_ms);
        self.series.retain(|_, s| s.last_seen >= cutoff);
        if self.series.len() > self.max_series {
            // Keep the largest processes; small ones cannot reach the
            // growth thresholds that matter to users anyway.
            let mut by_size: Vec<(ProcessIdentity, u64, UtcTime)> = self
                .series
                .values()
                .map(|s| (s.identity, s.latest_rss, s.last_seen))
                .collect();
            by_size.sort_by(|a, b| b.2.cmp(&a.2).then(b.1.cmp(&a.1)));
            for (id, _, _) in by_size.into_iter().skip(self.max_series) {
                self.series.remove(&id);
            }
        }
    }

    pub fn get(&self, id: &ProcessIdentity) -> Option<&ProcessSeries> {
        self.series.get(id)
    }

    pub fn series(&self) -> impl Iterator<Item = &ProcessSeries> {
        self.series.values()
    }

    pub fn len(&self) -> usize {
        self.series.len()
    }

    pub fn is_empty(&self) -> bool {
        self.series.is_empty()
    }

    /// Simple trend label for a process over its tracked window.
    pub fn trend(&self, id: &ProcessIdentity) -> Option<Trend> {
        let s = self.series.get(id)?;
        if s.points.len() < 10 || s.duration_ms() < 60_000 {
            return None;
        }
        let pts: Vec<(f64, f64)> = s
            .points
            .iter()
            .map(|(t, v)| (*t as f64 / 1000.0, *v as f64))
            .collect();
        let slope = crate::stats::theil_sen(&pts)?; // bytes per second
        let per_min = slope * 60.0;
        let base = s.points.back().map_or(1.0, |p| p.1 as f64).max(1.0);
        // Less than 0.5 %/min or 256 KiB/min counts as stable.
        let threshold = (base * 0.005).max(262_144.0);
        Some(if per_min > threshold {
            Trend::Rising
        } else if per_min < -threshold {
            Trend::Falling
        } else {
            Trend::Stable
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trend {
    Rising,
    Stable,
    Falling,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proc(pid: u32, start: Option<i64>, rss: u64) -> ProcessSample {
        let mut p = ProcessSample::new(
            ProcessIdentity {
                pid,
                start_time_ms: start,
            },
            "p",
        );
        p.rss_bytes = Some(rss);
        p
    }

    #[test]
    fn pid_reuse_starts_new_series() {
        let mut h = ProcessHistory::default();
        h.ingest(UtcTime(1000), &[proc(10, Some(1), 100)], false);
        h.ingest(UtcTime(2000), &[proc(10, Some(1), 110)], false);
        h.ingest(UtcTime(3000), &[proc(10, Some(2500), 5)], false);
        assert_eq!(h.len(), 2);
        let a = h
            .get(&ProcessIdentity {
                pid: 10,
                start_time_ms: Some(1),
            })
            .unwrap();
        assert_eq!(a.points.len(), 2);
        let b = h
            .get(&ProcessIdentity {
                pid: 10,
                start_time_ms: Some(2500),
            })
            .unwrap();
        assert_eq!(b.points.len(), 1);
    }

    #[test]
    fn unverifiable_identities_are_not_tracked() {
        let mut h = ProcessHistory::default();
        h.ingest(UtcTime(1000), &[proc(10, None, 100)], false);
        assert!(h.is_empty());
        assert_eq!(h.untracked_unverifiable, 1);
    }

    #[test]
    fn points_are_bounded_but_span_is_kept() {
        let mut h = ProcessHistory::new(10, 100, i64::MAX);
        for i in 0..10_000i64 {
            h.ingest(UtcTime(i * 1000), &[proc(1, Some(0), i as u64)], false);
        }
        let s = h
            .get(&ProcessIdentity {
                pid: 1,
                start_time_ms: Some(0),
            })
            .unwrap();
        assert!(s.points.len() <= 100);
        assert_eq!(s.points.front().unwrap().0, 0, "start of the span survives");
        assert_eq!(s.points.back().unwrap().0, 9_999_000);
    }

    #[test]
    fn series_limit_and_forgetting() {
        let mut h = ProcessHistory::new(2, 100, 5000);
        h.ingest(
            UtcTime(0),
            &[
                proc(1, Some(0), 10),
                proc(2, Some(0), 20),
                proc(3, Some(0), 30),
            ],
            false,
        );
        assert_eq!(h.len(), 2);
        assert!(
            h.get(&ProcessIdentity {
                pid: 1,
                start_time_ms: Some(0)
            })
            .is_none()
        );
        h.ingest(UtcTime(10_000), &[proc(4, Some(0), 1)], false);
        assert_eq!(h.len(), 1, "series not seen for 5 s are forgotten");
    }

    #[test]
    fn system_history_rejects_clock_going_back() {
        let mut h = SystemHistory::new(10);
        let p = |t| SystemPoint {
            t: UtcTime(t),
            total: Some(1),
            available: Some(1),
            used_estimate: Some(0),
            cache: None,
            swap_used: None,
            gap_before: false,
        };
        h.push(p(1000));
        h.push(p(500));
        h.push(p(2000));
        assert_eq!(h.len(), 2);
        assert_eq!(h.window(500).len(), 1);
    }

    #[test]
    fn trend_labels() {
        let mut h = ProcessHistory::default();
        for i in 0..60i64 {
            h.ingest(
                UtcTime(i * 2000),
                &[
                    proc(1, Some(0), 100_000_000 + i as u64 * 1_000_000),
                    proc(2, Some(0), 50_000_000),
                ],
                false,
            );
        }
        assert_eq!(
            h.trend(&ProcessIdentity {
                pid: 1,
                start_time_ms: Some(0)
            }),
            Some(Trend::Rising)
        );
        assert_eq!(
            h.trend(&ProcessIdentity {
                pid: 2,
                start_time_ms: Some(0)
            }),
            Some(Trend::Stable)
        );
    }
}
