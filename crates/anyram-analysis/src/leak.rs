//! Suspected sustained memory growth ("leak") heuristics.
//!
//! This module never claims to have *confirmed* a leak. It flags processes
//! whose memory floor rises steadily over a long enough observation and
//! explains the evidence, confidence and limitations. Defaults come from
//! [`LeakThresholds`] and are tunable heuristics, not validated limits.
//!
//! False positives are reduced by:
//! * ignoring a warm-up period after process start;
//! * fitting the *floor* (bucket minima) so GC/arena sawtooth peaks do not
//!   look like growth;
//! * requiring a robust (Theil–Sen) positive slope, a minimum absolute
//!   growth, growth across most of the window, a bounded drawdown and a
//!   late-window rate comparable to the early one (a plateau after warm-up
//!   is not sustained growth);
//! * keying history by PID + start time, so restarts never merge.

use crate::history::{ProcessHistory, ProcessSeries};
use crate::stats::{bucket_min, max_drawdown, median, theil_sen};
use anyram_core::config::LeakThresholds;
use anyram_core::units::{MIB, format_bytes, format_duration, format_mib_per_min};
use anyram_core::{Confidence, ProcessIdentity, ProcessMetricKind};
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// The only positive label AnyRAM uses.
pub const SUSPECTED_LABEL: &str = "Suspected sustained memory growth";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "verdict", rename_all = "snake_case")]
pub enum LeakVerdict {
    SuspectedSustainedGrowth,
    NoSustainedGrowth { reason: String },
    InsufficientData { reason: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LeakFinding {
    pub identity: ProcessIdentity,
    pub name: String,
    /// Human label; `Suspected sustained memory growth` or a negative label.
    pub label: String,
    #[serde(flatten)]
    pub verdict: LeakVerdict,
    pub metric: ProcessMetricKind,
    pub samples: usize,
    pub duration_secs: f64,
    pub start_bytes: Option<u64>,
    pub end_bytes: Option<u64>,
    pub growth_bytes: Option<i64>,
    /// Robust slope of the memory floor, bytes per second.
    pub rate_bytes_per_sec: Option<f64>,
    pub rate_mib_per_min: Option<f64>,
    pub confidence: Option<Confidence>,
    pub evidence: Vec<String>,
    pub limitations: Vec<String>,
}

impl LeakFinding {
    pub fn is_suspected(&self) -> bool {
        matches!(self.verdict, LeakVerdict::SuspectedSustainedGrowth)
    }
}

const WINDOWS: usize = 10;
const BUCKETS: usize = 60;

/// Analyse one series.
pub fn analyze_series(series: &ProcessSeries, t: &LeakThresholds) -> LeakFinding {
    let mut f = LeakFinding {
        identity: series.identity,
        name: series.name.clone(),
        label: "Insufficient data".into(),
        verdict: LeakVerdict::InsufficientData {
            reason: String::new(),
        },
        metric: series.metric,
        samples: 0,
        duration_secs: 0.0,
        start_bytes: None,
        end_bytes: None,
        growth_bytes: None,
        rate_bytes_per_sec: None,
        rate_mib_per_min: None,
        confidence: None,
        evidence: Vec::new(),
        limitations: Vec::new(),
    };

    // Drop the warm-up period after process start.
    let warm_from = series
        .start_time_ms()
        .map(|s| s.saturating_add(i64::try_from(t.warmup_secs).unwrap_or(i64::MAX / 1000) * 1000));
    let pts: Vec<(f64, f64)> = series
        .points
        .iter()
        .filter(|(ts, _)| warm_from.is_none_or(|w| *ts >= w))
        .map(|(ts, v)| (*ts as f64 / 1000.0, *v as f64))
        .collect();
    f.samples = pts.len();
    let (Some(first), Some(last)) = (pts.first(), pts.last()) else {
        f.verdict = LeakVerdict::InsufficientData {
            reason: "no samples after the warm-up period".into(),
        };
        return f;
    };
    let duration = last.0 - first.0;
    f.duration_secs = duration;
    if pts.len() < t.min_samples || duration < t.min_duration_secs as f64 {
        f.verdict = LeakVerdict::InsufficientData {
            reason: format!(
                "observed {} samples over {}; need at least {} samples over {}",
                pts.len(),
                format_duration(Duration::from_secs_f64(duration.max(0.0))),
                t.min_samples,
                format_duration(Duration::from_secs(t.min_duration_secs))
            ),
        };
        return f;
    }

    // Start/end levels: medians of the first and last 10 % of points.
    let k = (pts.len() / 10).max(3);
    let ys: Vec<f64> = pts.iter().map(|p| p.1).collect();
    let start = median(&ys[..k]).unwrap_or(first.1);
    let end = median(&ys[ys.len() - k..]).unwrap_or(last.1);
    let growth = end - start;
    f.start_bytes = Some(start.max(0.0) as u64);
    f.end_bytes = Some(end.max(0.0) as u64);
    f.growth_bytes = Some(growth as i64);

    let floor = bucket_min(&pts, BUCKETS);
    let slope = theil_sen(&floor).unwrap_or(0.0);
    f.rate_bytes_per_sec = Some(slope);
    f.rate_mib_per_min = Some(slope * 60.0 / MIB as f64);

    let no = |f: &mut LeakFinding, reason: String| {
        f.label = "No sustained growth".into();
        f.verdict = LeakVerdict::NoSustainedGrowth { reason };
    };

    if slope <= 0.0 {
        no(
            &mut f,
            format!(
                "memory floor trend is flat or falling ({})",
                format_mib_per_min(slope)
            ),
        );
        return f;
    }
    if growth < t.min_growth_bytes as f64 {
        no(
            &mut f,
            format!(
                "growth {} is below the {} minimum",
                fmt_signed(growth),
                format_bytes(t.min_growth_bytes)
            ),
        );
        return f;
    }

    // Growth must persist across the window: compare floors of WINDOWS
    // equal time slices.
    let win_floor = bucket_min(&pts, WINDOWS);
    let rising = win_floor.windows(2).filter(|w| w[1].1 > w[0].1).count();
    let rising_frac = if win_floor.len() > 1 {
        rising as f64 / (win_floor.len() - 1) as f64
    } else {
        0.0
    };
    if rising_frac < t.min_rising_fraction {
        no(
            &mut f,
            format!(
                "memory floor rose in only {:.0}% of time slices (need {:.0}%)",
                rising_frac * 100.0,
                t.min_rising_fraction * 100.0
            ),
        );
        return f;
    }

    let floor_ys: Vec<f64> = floor.iter().map(|p| p.1).collect();
    let dd = max_drawdown(&floor_ys);
    if dd > growth * t.max_drawdown_fraction {
        no(
            &mut f,
            format!(
                "memory floor dropped by {} at some point ({}% of the total growth), which is not sustained growth",
                format_bytes(dd as u64),
                (dd / growth * 100.0).round()
            ),
        );
        return f;
    }

    let mid = first.0 + duration / 2.0;
    let early: Vec<(f64, f64)> = floor.iter().copied().filter(|p| p.0 <= mid).collect();
    let late: Vec<(f64, f64)> = floor.iter().copied().filter(|p| p.0 > mid).collect();
    let early_slope = theil_sen(&early).unwrap_or(slope);
    let late_slope = theil_sen(&late).unwrap_or(slope);
    if late_slope <= 0.0
        || (early_slope > 0.0 && late_slope < early_slope * t.min_late_rate_fraction)
    {
        no(
            &mut f,
            format!(
                "growth slowed from {} to {} in the second half; this looks like warm-up reaching a plateau",
                format_mib_per_min(early_slope),
                format_mib_per_min(late_slope)
            ),
        );
        return f;
    }

    // Suspected. Grade confidence.
    let mut conf = Confidence::High;
    let mut limitations = vec![
        "Growth was inferred from external measurements; AnyRAM cannot see the application's heap or intent.".to_string(),
        "Caches, buffers and workload changes can grow memory legitimately.".to_string(),
    ];
    let downgrade = |c: Confidence| match c {
        Confidence::High => Confidence::Medium,
        _ => Confidence::Low,
    };
    if !series.metric.excludes_shared() {
        conf = downgrade(conf);
        limitations.push(
            "Measured with RSS/working set, which includes shared pages; a private or PSS metric was not available.".into(),
        );
    }
    if duration < 2.0 * t.min_duration_secs as f64 {
        conf = downgrade(conf);
        limitations.push("Observation is short; longer observation would raise confidence.".into());
    }
    let fit_resid: Vec<f64> = {
        let b = crate::stats::intercept(&floor, slope).unwrap_or(0.0);
        floor
            .iter()
            .map(|(x, y)| (y - (slope * x + b)).abs())
            .collect()
    };
    let noise = median(&fit_resid).unwrap_or(0.0);
    if noise > growth * 0.25 {
        conf = downgrade(conf);
        limitations.push("Memory fluctuates strongly around the trend.".into());
    }
    if series.gaps > 0 {
        conf = downgrade(conf);
        limitations.push(format!(
            "{} sampling gap(s) (sleep, stall or pause) occurred during observation.",
            series.gaps
        ));
    }

    f.label = SUSPECTED_LABEL.into();
    f.verdict = LeakVerdict::SuspectedSustainedGrowth;
    f.confidence = Some(conf);
    f.evidence = vec![
        format!(
            "{} grew from {} to {} ({}) over {}",
            series.metric.label(),
            format_bytes(start as u64),
            format_bytes(end as u64),
            fmt_signed(growth),
            format_duration(Duration::from_secs_f64(duration))
        ),
        format!("robust floor trend {}", format_mib_per_min(slope)),
        format!("floor rose in {:.0}% of time slices", rising_frac * 100.0),
        format!("largest floor drop {}", format_bytes(dd as u64)),
        format!(
            "rate first half {} vs second half {}",
            format_mib_per_min(early_slope),
            format_mib_per_min(late_slope)
        ),
        format!("{} samples", pts.len()),
    ];
    f.limitations = limitations;
    f
}

fn fmt_signed(bytes: f64) -> String {
    if bytes < 0.0 {
        format!("-{}", format_bytes((-bytes) as u64))
    } else {
        format!("+{}", format_bytes(bytes as u64))
    }
}

/// Analyse every tracked series, returning suspected findings first
/// (sorted by rate) followed by the others.
pub fn detect(history: &ProcessHistory, t: &LeakThresholds) -> Vec<LeakFinding> {
    let mut out: Vec<LeakFinding> = history.series().map(|s| analyze_series(s, t)).collect();
    out.sort_by(|a, b| {
        b.is_suspected().cmp(&a.is_suspected()).then(
            b.rate_bytes_per_sec
                .unwrap_or(f64::MIN)
                .total_cmp(&a.rate_bytes_per_sec.unwrap_or(f64::MIN)),
        )
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::ProcessHistory;
    use anyram_core::{ProcessSample, time::UtcTime};

    const START: i64 = 1_000_000_000;

    /// Feed `n` samples every `step_ms`; `f(i)` gives anon bytes.
    fn run(n: usize, step_ms: i64, start_offset_ms: i64, f: impl Fn(usize) -> u64) -> LeakFinding {
        run_with(
            n,
            step_ms,
            start_offset_ms,
            f,
            true,
            &LeakThresholds::default(),
        )
    }

    fn run_with(
        n: usize,
        step_ms: i64,
        start_offset_ms: i64,
        f: impl Fn(usize) -> u64,
        private: bool,
        t: &LeakThresholds,
    ) -> LeakFinding {
        let mut h = ProcessHistory::new(10, 2000, i64::MAX);
        let id = ProcessIdentity {
            pid: 42,
            start_time_ms: Some(START),
        };
        for i in 0..n {
            let mut p = ProcessSample::new(id, "app");
            let v = f(i);
            p.rss_bytes = Some(v + 50 * MIB);
            if private {
                p.anon_rss_bytes = Some(v);
                p.swap_bytes = Some(0);
            }
            h.ingest(
                UtcTime(START + start_offset_ms + i as i64 * step_ms),
                &[p],
                false,
            );
        }
        analyze_series(h.get(&id).unwrap(), t)
    }

    /// Small deterministic pseudo-noise in [-1, 1].
    fn noise(i: usize) -> f64 {
        let x = (i as u64).wrapping_mul(2_654_435_761) % 1000;
        x as f64 / 500.0 - 1.0
    }

    #[test]
    fn steady_growth_is_suspected() {
        // ~23 min at 2 s, +0.1 MiB per sample = +70 MiB total, after warm-up.
        let f = run(700, 2000, 300_000, |i| 200 * MIB + i as u64 * MIB / 10);
        assert!(f.is_suspected(), "{f:?}");
        assert_eq!(f.label, SUSPECTED_LABEL);
        assert!(f.rate_mib_per_min.unwrap() > 2.5 && f.rate_mib_per_min.unwrap() < 3.5);
        assert_eq!(f.confidence, Some(Confidence::High));
        assert!(!f.limitations.is_empty());
    }

    #[test]
    fn never_says_confirmed() {
        let f = run(600, 2000, 300_000, |i| 200 * MIB + i as u64 * MIB / 10);
        let json = serde_json::to_string(&f).unwrap().to_lowercase();
        assert!(!json.contains("confirmed"));
    }

    #[test]
    fn constant_memory_is_not_flagged() {
        let f = run(600, 2000, 300_000, |i| {
            300 * MIB + (noise(i) * 2.0 * MIB as f64) as u64
        });
        assert!(!f.is_suspected(), "{f:?}");
    }

    #[test]
    fn gc_sawtooth_with_flat_floor_is_not_flagged() {
        // Grows 40 MiB then drops back, repeatedly (GC-like).
        let f = run(600, 2000, 300_000, |i| {
            200 * MIB + ((i % 50) as u64) * 800 * 1024
        });
        assert!(!f.is_suspected(), "{f:?}");
    }

    #[test]
    fn gc_sawtooth_with_rising_floor_is_flagged() {
        let f = run(900, 2000, 300_000, |i| {
            200 * MIB + i as u64 * MIB / 12 + ((i % 30) as u64) * 512 * 1024
        });
        assert!(f.is_suspected(), "{f:?}");
    }

    #[test]
    fn warmup_then_plateau_is_not_flagged() {
        // Fast growth for 5 minutes after warm-up, then flat for 15.
        let f = run(600, 2000, 120_000, |i| {
            100 * MIB + (i.min(150) as u64) * MIB / 2
        });
        assert!(!f.is_suspected(), "{f:?}");
    }

    #[test]
    fn startup_growth_inside_warmup_is_ignored() {
        // All growth happens in the first 2 minutes (warm-up), then flat.
        let f = run(400, 2000, 0, |i| 100 * MIB + (i.min(60) as u64) * 2 * MIB);
        assert!(!f.is_suspected(), "{f:?}");
    }

    #[test]
    fn short_observation_is_insufficient() {
        let f = run(100, 2000, 300_000, |i| 100 * MIB + i as u64 * MIB);
        assert!(
            matches!(f.verdict, LeakVerdict::InsufficientData { .. }),
            "{f:?}"
        );
    }

    #[test]
    fn small_growth_is_below_threshold() {
        let f = run(600, 2000, 300_000, |i| 100 * MIB + i as u64 * 20 * 1024);
        assert!(
            matches!(f.verdict, LeakVerdict::NoSustainedGrowth { .. }),
            "{f:?}"
        );
    }

    #[test]
    fn rss_only_lowers_confidence() {
        let f = run_with(
            1200,
            2000,
            300_000,
            |i| 200 * MIB + i as u64 * MIB / 10,
            false,
            &LeakThresholds::default(),
        );
        assert!(f.is_suspected());
        assert_eq!(f.metric, ProcessMetricKind::Rss);
        assert_eq!(f.confidence, Some(Confidence::Medium));
    }

    #[test]
    fn big_drop_breaks_sustained_growth() {
        let f = run(600, 2000, 300_000, |i| {
            let base = 200 * MIB + i as u64 * MIB / 10;
            if (300..320).contains(&i) {
                base - 50 * MIB
            } else {
                base
            }
        });
        assert!(!f.is_suspected(), "{f:?}");
    }

    #[test]
    fn restart_does_not_merge_into_growth() {
        // Old instance at high memory exits, new instance starts low and
        // stays flat: neither identity shows sustained growth.
        let mut h = ProcessHistory::new(10, 2000, i64::MAX);
        let old = ProcessIdentity {
            pid: 7,
            start_time_ms: Some(START),
        };
        let new = ProcessIdentity {
            pid: 7,
            start_time_ms: Some(START + 1_500_000),
        };
        for i in 0..1200i64 {
            let t = START + 300_000 + i * 2000;
            let (id, v) = if t < START + 1_500_000 {
                (old, 400 * MIB)
            } else {
                (new, 100 * MIB)
            };
            let mut p = ProcessSample::new(id, "svc");
            p.anon_rss_bytes = Some(v);
            h.ingest(UtcTime(t), &[p], false);
        }
        let findings = detect(&h, &LeakThresholds::default());
        assert_eq!(findings.len(), 2);
        assert!(findings.iter().all(|f| !f.is_suspected()));
    }
}
