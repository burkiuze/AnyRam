//! Short-term projection of system memory use.
//!
//! A robust linear trend (Theil–Sen) over the last 15–60 minutes of the
//! `used_estimate` series, with an uncertainty band from the residual
//! spread and the disagreement between recent and overall slopes. No
//! projection is produced when data is short, noisy, interrupted or the
//! load just changed. This is plain statistics, not AI.

use crate::history::SystemPoint;
use crate::stats::{intercept, mad, theil_sen};
use anyram_core::config::PredictionConfig;
use anyram_core::time::UtcTime;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Projection {
    pub horizon_secs: u64,
    pub at: UtcTime,
    /// Projected `used_estimate` bytes.
    pub used_bytes: u64,
    pub used_low_bytes: u64,
    pub used_high_bytes: u64,
    /// `total - used`, clamped at zero.
    pub available_bytes: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum PredictionOutcome {
    Available {
        slope_bytes_per_sec: f64,
        window_secs: f64,
        samples: usize,
        projections: Vec<Projection>,
        assumptions: Vec<String>,
    },
    Unavailable {
        reason: String,
    },
}

pub fn predict(points: &[SystemPoint], cfg: &PredictionConfig) -> PredictionOutcome {
    let unavailable = |r: &str| PredictionOutcome::Unavailable { reason: r.into() };
    let Some(last) = points.last() else {
        return unavailable("no history yet");
    };
    let from = last
        .t
        .add_millis(-(i64::try_from(cfg.max_window_secs).unwrap_or(3600) * 1000));
    let window: Vec<&SystemPoint> = points.iter().filter(|p| p.t >= from).collect();
    // Only the stretch after the most recent gap is usable.
    let start = window.iter().rposition(|p| p.gap_before).unwrap_or(0);
    let window = &window[start..];
    let pts: Vec<(f64, f64)> = window
        .iter()
        .filter_map(|p| Some((p.t.as_secs_f64(), p.used_estimate? as f64)))
        .collect();
    let (Some(first), Some(lastp)) = (pts.first(), pts.last()) else {
        return unavailable("used memory estimate is not available on this platform");
    };
    let span = lastp.0 - first.0;
    if span < cfg.min_window_secs as f64 || pts.len() < 30 {
        return unavailable(&format!(
            "need at least {} minutes of uninterrupted history (have {:.0} min)",
            cfg.min_window_secs / 60,
            span / 60.0
        ));
    }
    let Some(slope) = theil_sen(&pts) else {
        return unavailable("could not fit a trend");
    };
    let b = intercept(&pts, slope).unwrap_or(lastp.1);
    let resid: Vec<f64> = pts.iter().map(|(x, y)| y - (slope * x + b)).collect();
    let sigma = mad(&resid).unwrap_or(0.0) * 1.4826;
    let total = window.iter().rev().find_map(|p| p.total);

    // Recent change: slope over the last third vs the whole window.
    let cut = first.0 + span * 2.0 / 3.0;
    let recent: Vec<(f64, f64)> = pts.iter().copied().filter(|p| p.0 >= cut).collect();
    let recent_slope = theil_sen(&recent).unwrap_or(slope);
    let scale = total.map_or(lastp.1.abs().max(1.0), |t| t as f64);
    // Ignore sub-0.01 %/min wiggles when comparing directions.
    let tiny = scale * 0.0001 / 60.0;
    if (recent_slope.abs() > tiny || slope.abs() > tiny)
        && (recent_slope.signum() != slope.signum()
            || (recent_slope - slope).abs() > slope.abs().max(tiny) * 2.0)
    {
        return unavailable(
            "memory use changed direction or pace recently; a linear projection would be misleading",
        );
    }
    if sigma > scale * 0.05 {
        return unavailable("memory use is too noisy for a meaningful projection");
    }

    let slope_err = (recent_slope - slope).abs();
    let projections = cfg
        .horizons_secs
        .iter()
        .map(|h| {
            let hs = *h as f64;
            let x = lastp.0 + hs;
            let y = slope * x + b;
            let band = 2.0 * sigma + slope_err * hs;
            let clamp = |v: f64| {
                let v = v.max(0.0);
                total.map_or(v, |t| v.min(t as f64)) as u64
            };
            let used = clamp(y);
            Projection {
                horizon_secs: *h,
                at: last.t.add_millis(i64::try_from(*h).unwrap_or(0) * 1000),
                used_bytes: used,
                used_low_bytes: clamp(y - band),
                used_high_bytes: clamp(y + band),
                available_bytes: total.map(|t| t.saturating_sub(used)),
            }
        })
        .collect();
    PredictionOutcome::Available {
        slope_bytes_per_sec: slope,
        window_secs: span,
        samples: pts.len(),
        projections,
        assumptions: vec![
            "assumes the recent workload continues unchanged".into(),
            "linear trend; caches and the OS may reclaim memory before any limit is reached".into(),
            "starting or closing applications invalidates the projection".into(),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyram_core::units::{GIB, MIB};

    fn series(n: usize, step_ms: i64, f: impl Fn(usize) -> u64) -> Vec<SystemPoint> {
        (0..n)
            .map(|i| SystemPoint {
                t: UtcTime(1_000_000 + i as i64 * step_ms),
                total: Some(16 * GIB),
                available: Some(16 * GIB - f(i)),
                used_estimate: Some(f(i)),
                cache: None,
                swap_used: None,
                gap_before: false,
            })
            .collect()
    }

    #[test]
    fn insufficient_history() {
        let s = series(100, 2000, |_| 4 * GIB);
        assert!(matches!(
            predict(&s, &PredictionConfig::default()),
            PredictionOutcome::Unavailable { .. }
        ));
        assert!(matches!(
            predict(&[], &PredictionConfig::default()),
            PredictionOutcome::Unavailable { .. }
        ));
    }

    #[test]
    fn linear_growth_projects() {
        // +1 MiB per 2 s sample for 30 min.
        let s = series(900, 2000, |i| 4 * GIB + i as u64 * MIB);
        match predict(&s, &PredictionConfig::default()) {
            PredictionOutcome::Available {
                projections,
                slope_bytes_per_sec,
                ..
            } => {
                assert!((slope_bytes_per_sec - MIB as f64 / 2.0).abs() < 1000.0);
                let p5 = &projections[0];
                let expected = 4 * GIB + 899 * MIB + 150 * MIB;
                assert!((p5.used_bytes as i64 - expected as i64).abs() < (2 * MIB) as i64);
                assert!(p5.used_low_bytes <= p5.used_bytes && p5.used_bytes <= p5.used_high_bytes);
                assert_eq!(projections.len(), 2);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn flat_series_projects_flat() {
        let s = series(900, 2000, |_| 4 * GIB);
        match predict(&s, &PredictionConfig::default()) {
            PredictionOutcome::Available { projections, .. } => {
                assert_eq!(projections[1].used_bytes, 4 * GIB);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn sudden_change_refuses() {
        let s = series(900, 2000, |i| {
            if i < 700 {
                4 * GIB
            } else {
                4 * GIB + (i as u64 - 700) * 20 * MIB
            }
        });
        assert!(matches!(
            predict(&s, &PredictionConfig::default()),
            PredictionOutcome::Unavailable { .. }
        ));
    }

    #[test]
    fn gap_resets_window() {
        let mut s = series(900, 2000, |i| 4 * GIB + i as u64 * MIB);
        s[800].gap_before = true;
        assert!(matches!(
            predict(&s, &PredictionConfig::default()),
            PredictionOutcome::Unavailable { .. }
        ));
    }

    #[test]
    fn projection_is_clamped_to_total() {
        let s = series(900, 2000, |i| 15 * GIB + i as u64 * MIB);
        if let PredictionOutcome::Available { projections, .. } =
            predict(&s, &PredictionConfig::default())
        {
            assert!(projections.iter().all(|p| p.used_high_bytes <= 16 * GIB));
            assert!(projections.iter().all(|p| p.available_bytes.is_some()));
        }
    }
}
