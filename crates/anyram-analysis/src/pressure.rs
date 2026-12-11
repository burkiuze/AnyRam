//! Memory pressure classification with hysteresis.
//!
//! Several independent signals are classified against configurable
//! thresholds. A single "RAM percent" figure is never enough for a
//! definitive verdict: when available memory is the only alarming signal,
//! the level is capped (High if corroborating signals are missing,
//! Elevated if they are present and calm). Level changes require several
//! consecutive samples, and de-escalation uses relaxed thresholds, so the
//! status does not flap around a boundary.

use anyram_core::config::PressureThresholds;
use anyram_core::units::format_bytes;
use anyram_core::{NativePressure, PagingCounters, PressureLevel, SystemSnapshot, time::UtcTime};
use serde::{Deserialize, Serialize};

/// One signal that contributed to the assessment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PressureSignal {
    /// Stable identifier: `available_ratio`, `psi_some_avg10`,
    /// `psi_full_avg10`, `commit_ratio`, `swap_in_rate`, `native_pressure`.
    pub id: String,
    pub value: f64,
    pub unit: String,
    pub level: PressureLevel,
    pub detail: String,
}

/// Result of evaluating one snapshot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PressureAssessment {
    /// The stabilised level (after hysteresis). This is what UIs show.
    pub level: PressureLevel,
    /// The level this sample alone would produce.
    pub raw_level: PressureLevel,
    pub signals: Vec<PressureSignal>,
    /// Signals that could not be evaluated, with reasons.
    pub missing: Vec<String>,
    /// Short human-readable reasoning.
    pub explanation: String,
    /// `true` when the level was capped because only the available-memory
    /// ratio was alarming.
    pub capped_single_signal: bool,
}

/// Direction in which a signal gets worse.
#[derive(Clone, Copy)]
enum Worse {
    Lower,
    Higher,
}

/// Classify `value` against ascending (Higher) or descending (Lower)
/// thresholds `[elevated, high, critical]`. `relax` > 0 shifts the
/// thresholds towards "worse" so that leaving a level is harder.
fn classify(value: f64, t: &[f64; 3], dir: Worse, relax: f64) -> PressureLevel {
    let levels = [
        PressureLevel::Critical,
        PressureLevel::High,
        PressureLevel::Elevated,
    ];
    for (i, level) in levels.iter().enumerate() {
        let th = t[2 - i];
        let hit = match dir {
            Worse::Lower => value < th * (1.0 + relax),
            Worse::Higher => value >= th * (1.0 - relax),
        };
        if hit {
            return *level;
        }
    }
    PressureLevel::Normal
}

#[derive(Debug, Clone)]
struct Evaluation {
    raw: PressureLevel,
    signals: Vec<PressureSignal>,
    missing: Vec<String>,
    capped: bool,
}

/// Stateful evaluator: feed snapshots in time order.
#[derive(Debug, Clone)]
pub struct PressureEvaluator {
    thresholds: PressureThresholds,
    page_size: u64,
    current: PressureLevel,
    pending_up: Vec<PressureLevel>,
    pending_down: Vec<PressureLevel>,
    prev_paging: Option<(UtcTime, PagingCounters)>,
}

impl PressureEvaluator {
    /// `page_size` converts swap page counters to bytes (4096 if unknown).
    pub fn new(thresholds: PressureThresholds, page_size: Option<u64>) -> Self {
        Self {
            thresholds,
            page_size: page_size.unwrap_or(4096),
            current: PressureLevel::Unknown,
            pending_up: Vec::new(),
            pending_down: Vec::new(),
            prev_paging: None,
        }
    }

    pub fn current(&self) -> PressureLevel {
        self.current
    }

    /// Evaluate a snapshot. `gap_before` must be `true` when the snapshot
    /// follows a sampling gap; rates are then not computed across it.
    pub fn evaluate(&mut self, snap: &SystemSnapshot, gap_before: bool) -> PressureAssessment {
        if gap_before {
            self.prev_paging = None;
        }
        let swap_rate = self.swap_in_rate(snap);
        let strict = self.signals(snap, swap_rate, 0.0);
        let relaxed = self.signals(snap, swap_rate, self.thresholds.hysteresis_margin);
        let need = self.thresholds.consecutive_samples.max(1) as usize;

        let next = if self.current == PressureLevel::Unknown || strict.raw == PressureLevel::Unknown
        {
            // First evaluation, or signals vanished: follow immediately.
            self.pending_up.clear();
            self.pending_down.clear();
            strict.raw
        } else if strict.raw > self.current {
            self.pending_down.clear();
            self.pending_up.push(strict.raw);
            if self.pending_up.len() >= need {
                // Escalate to the lowest level seen during the streak so a
                // single spike does not jump straight to Critical.
                let to = self.pending_up.iter().copied().min().unwrap_or(strict.raw);
                self.pending_up.clear();
                to.max(self.current)
            } else {
                self.current
            }
        } else if relaxed.raw < self.current {
            self.pending_up.clear();
            self.pending_down.push(relaxed.raw);
            if self.pending_down.len() >= need {
                let to = self
                    .pending_down
                    .iter()
                    .copied()
                    .max()
                    .unwrap_or(relaxed.raw);
                self.pending_down.clear();
                to.min(self.current)
            } else {
                self.current
            }
        } else {
            self.pending_up.clear();
            self.pending_down.clear();
            self.current
        };
        self.current = next;

        let explanation = explain(next, &strict);
        PressureAssessment {
            level: next,
            raw_level: strict.raw,
            signals: strict.signals,
            missing: strict.missing,
            explanation,
            capped_single_signal: strict.capped,
        }
    }

    fn swap_in_rate(&mut self, snap: &SystemSnapshot) -> Option<f64> {
        let cur = snap.paging.value()?;
        let prev = self.prev_paging.replace((snap.timestamp, cur));
        let (pt, pc) = prev?;
        let dt = snap.timestamp.millis_since(pt) as f64 / 1000.0;
        if dt <= 0.0 || cur.swap_in_pages < pc.swap_in_pages {
            return None; // clock went backwards or counters reset
        }
        let pages = (cur.swap_in_pages - pc.swap_in_pages) as f64;
        Some(pages * self.page_size as f64 / dt)
    }

    fn signals(&self, snap: &SystemSnapshot, swap_rate: Option<f64>, relax: f64) -> Evaluation {
        let t = &self.thresholds;
        let mut signals = Vec::new();
        let mut missing = Vec::new();

        match snap.available_ratio() {
            Some(r) => {
                let limited = snap
                    .cgroup
                    .as_ref()
                    .and_then(|c| c.effective_limit(snap.total_bytes.value()))
                    .is_some();
                let level = classify(r, &t.available_ratio, Worse::Lower, relax);
                signals.push(PressureSignal {
                    id: "available_ratio".into(),
                    value: r * 100.0,
                    unit: "%".into(),
                    level,
                    detail: format!(
                        "{:.1}% of {} memory available (Elevated below {:.0}%, High below {:.0}%, Critical below {:.0}%)",
                        r * 100.0,
                        if limited { "the cgroup's" } else { "total" },
                        t.available_ratio[0] * 100.0,
                        t.available_ratio[1] * 100.0,
                        t.available_ratio[2] * 100.0
                    ),
                });
            }
            None => missing.push("available_ratio: available or total memory unknown".into()),
        }

        match snap.psi.value() {
            Some(p) => {
                signals.push(PressureSignal {
                    id: "psi_some_avg10".into(),
                    value: p.some_avg10,
                    unit: "%".into(),
                    level: classify(p.some_avg10, &t.psi_some_avg10, Worse::Higher, relax),
                    detail: format!(
                        "some task stalled on memory {:.1}% of the last 10 s",
                        p.some_avg10
                    ),
                });
                if let Some(full) = p.full_avg10 {
                    signals.push(PressureSignal {
                        id: "psi_full_avg10".into(),
                        value: full,
                        unit: "%".into(),
                        level: classify(full, &t.psi_full_avg10, Worse::Higher, relax),
                        detail: format!("all tasks stalled on memory {full:.1}% of the last 10 s"),
                    });
                }
            }
            None => missing.push(format!(
                "psi: {}",
                snap.psi
                    .reason
                    .clone()
                    .unwrap_or_else(|| "not available".into())
            )),
        }

        match (
            snap.commit_used_bytes.value(),
            snap.commit_limit_bytes.value(),
            snap.commit_limit_enforced,
        ) {
            (Some(used), Some(limit), Some(true)) if limit > 0 => {
                let r = used as f64 / limit as f64;
                signals.push(PressureSignal {
                    id: "commit_ratio".into(),
                    value: r * 100.0,
                    unit: "%".into(),
                    level: classify(r, &t.commit_ratio, Worse::Higher, relax),
                    detail: format!(
                        "commit charge {} of {} limit ({:.1}%)",
                        format_bytes(used),
                        format_bytes(limit),
                        r * 100.0
                    ),
                });
            }
            (_, _, Some(false)) => missing.push(
                "commit_ratio: commit limit is not enforced on this system (overcommit)".into(),
            ),
            _ => missing.push("commit_ratio: commit charge/limit not available".into()),
        }

        match swap_rate {
            Some(rate) => signals.push(PressureSignal {
                id: "swap_in_rate".into(),
                value: rate,
                unit: "B/s".into(),
                level: classify(rate, &t.swap_in_bytes_per_sec, Worse::Higher, relax),
                detail: format!("{}/s swapped in", format_bytes(rate as u64)),
            }),
            None if snap.paging.is_available() => {
                missing.push("swap_in_rate: needs two consecutive samples without a gap".into())
            }
            None => missing.push("swap_in_rate: paging counters not available".into()),
        }

        if let Some(np) = snap.native_pressure.value() {
            let level = match np {
                NativePressure::Normal => PressureLevel::Normal,
                NativePressure::Warning => PressureLevel::High,
                NativePressure::Critical => PressureLevel::Critical,
            };
            signals.push(PressureSignal {
                id: "native_pressure".into(),
                value: f64::from(level.rank()),
                unit: "level".into(),
                level,
                detail: format!("operating system reports {np:?} memory pressure"),
            });
        }

        if signals.is_empty() {
            return Evaluation {
                raw: PressureLevel::Unknown,
                signals,
                missing,
                capped: false,
            };
        }

        let mut raw = signals
            .iter()
            .map(|s| s.level)
            .max()
            .unwrap_or(PressureLevel::Unknown);
        let mut capped = false;
        let corroborating: Vec<&PressureSignal> = signals
            .iter()
            .filter(|s| s.id != "available_ratio")
            .collect();
        let only_ratio_alarming = signals
            .iter()
            .filter(|s| s.level > PressureLevel::Normal)
            .all(|s| s.id == "available_ratio");
        if only_ratio_alarming && raw > PressureLevel::Elevated {
            let cap = if corroborating.is_empty() {
                PressureLevel::High
            } else {
                PressureLevel::Elevated
            };
            if raw > cap {
                raw = cap;
                capped = true;
            }
        }
        Evaluation {
            raw,
            signals,
            missing,
            capped,
        }
    }
}

fn explain(level: PressureLevel, e: &Evaluation) -> String {
    if level == PressureLevel::Unknown {
        return "Not enough signals to judge memory pressure.".into();
    }
    let mut parts: Vec<String> = e
        .signals
        .iter()
        .filter(|s| s.level > PressureLevel::Normal)
        .map(|s| format!("{} ({})", s.detail, s.level.label()))
        .collect();
    if parts.is_empty() {
        parts.push("all evaluated signals are within normal ranges".into());
    }
    let mut text = format!("{}: {}.", level.label(), parts.join("; "));
    if e.capped {
        text.push_str(
            " Level capped: low available memory alone does not prove a performance problem without stall, swap or commit evidence.",
        );
    }
    if level != e.raw {
        text.push_str(&format!(
            " This sample alone suggests {}; waiting for consecutive samples before changing.",
            e.raw.label()
        ));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyram_core::metric::Metric;
    use anyram_core::units::{GIB, MIB};
    use anyram_core::{CgroupMemory, PsiMemory};

    fn snap(avail_ratio: f64) -> SystemSnapshot {
        let mut s = SystemSnapshot::empty(UtcTime(0));
        s.total_bytes = Metric::exact(16 * GIB, "t");
        s.available_bytes = Metric::exact((16.0 * GIB as f64 * avail_ratio) as u64, "t");
        s
    }

    fn psi(some: f64, full: f64) -> Metric<PsiMemory> {
        Metric::exact(
            PsiMemory {
                some_avg10: some,
                some_avg60: some,
                some_avg300: some,
                some_total_us: 0,
                full_avg10: Some(full),
                full_avg60: Some(full),
                full_avg300: Some(full),
                full_total_us: Some(0),
            },
            "t",
        )
    }

    fn eval() -> PressureEvaluator {
        PressureEvaluator::new(PressureThresholds::default(), Some(4096))
    }

    #[test]
    fn unknown_without_signals() {
        let mut e = eval();
        let a = e.evaluate(&SystemSnapshot::empty(UtcTime(0)), false);
        assert_eq!(a.level, PressureLevel::Unknown);
        assert!(!a.missing.is_empty());
    }

    #[test]
    fn normal_with_plenty_available() {
        let mut e = eval();
        let a = e.evaluate(&snap(0.6), false);
        assert_eq!(a.level, PressureLevel::Normal);
        assert!(a.missing.iter().any(|m| m.starts_with("psi")));
    }

    #[test]
    fn ratio_alone_is_capped_at_high_when_nothing_corroborates() {
        let mut e = eval();
        let a = e.evaluate(&snap(0.02), false);
        assert_eq!(a.raw_level, PressureLevel::High);
        assert!(a.capped_single_signal);
        assert!(a.explanation.contains("capped"));
    }

    #[test]
    fn ratio_alone_is_elevated_when_psi_is_calm() {
        let mut e = eval();
        let mut s = snap(0.02);
        s.psi = psi(0.0, 0.0);
        let a = e.evaluate(&s, false);
        assert_eq!(a.raw_level, PressureLevel::Elevated);
        assert!(a.capped_single_signal);
    }

    #[test]
    fn corroborated_critical() {
        let mut e = eval();
        let mut s = snap(0.02);
        s.psi = psi(40.0, 20.0);
        let a = e.evaluate(&s, false);
        assert_eq!(a.level, PressureLevel::Critical);
        assert!(!a.capped_single_signal);
    }

    #[test]
    fn hysteresis_requires_consecutive_samples() {
        let mut e = eval();
        let calm = {
            let mut s = snap(0.6);
            s.psi = psi(0.0, 0.0);
            s
        };
        let hot = {
            let mut s = snap(0.6);
            s.psi = psi(20.0, 0.0); // High by PSI some
            s
        };
        assert_eq!(e.evaluate(&calm, false).level, PressureLevel::Normal);
        assert_eq!(e.evaluate(&hot, false).level, PressureLevel::Normal);
        assert_eq!(e.evaluate(&hot, false).level, PressureLevel::Normal);
        assert_eq!(e.evaluate(&hot, false).level, PressureLevel::High);
        // A single calm sample does not drop the level.
        assert_eq!(e.evaluate(&calm, false).level, PressureLevel::High);
        assert_eq!(e.evaluate(&hot, false).level, PressureLevel::High);
        for _ in 0..2 {
            assert_eq!(e.evaluate(&calm, false).level, PressureLevel::High);
        }
        assert_eq!(e.evaluate(&calm, false).level, PressureLevel::Normal);
    }

    #[test]
    fn no_flapping_around_threshold() {
        let mut e = eval();
        let at = |v: f64| {
            let mut s = snap(0.6);
            s.psi = psi(v, 0.0);
            s
        };
        e.evaluate(&at(0.0), false);
        for _ in 0..3 {
            e.evaluate(&at(16.0), false);
        }
        assert_eq!(e.current(), PressureLevel::High);
        // Oscillating just below the High threshold (15) stays inside the
        // hysteresis band (15 * 0.85 = 12.75) and must not de-escalate.
        let mut changes = 0;
        let mut prev = e.current();
        for i in 0..40 {
            let v = if i % 2 == 0 { 14.0 } else { 15.5 };
            let l = e.evaluate(&at(v), false).level;
            if l != prev {
                changes += 1;
                prev = l;
            }
        }
        assert_eq!(changes, 0);
    }

    #[test]
    fn single_spike_does_not_jump_to_critical() {
        let mut e = eval();
        let mk = |v: f64| {
            let mut s = snap(0.6);
            s.psi = psi(v, 0.0);
            s
        };
        e.evaluate(&mk(0.0), false);
        e.evaluate(&mk(50.0), false);
        e.evaluate(&mk(6.0), false);
        let a = e.evaluate(&mk(6.0), false);
        assert_eq!(a.level, PressureLevel::Elevated);
    }

    #[test]
    fn swap_in_rate_and_gap_handling() {
        let mut e = eval();
        let mk = |t: i64, pages: u64| {
            let mut s = snap(0.6);
            s.timestamp = UtcTime(t);
            s.paging = Metric::exact(
                PagingCounters {
                    swap_in_pages: pages,
                    swap_out_pages: 0,
                    major_faults: 0,
                },
                "t",
            );
            s
        };
        let a = e.evaluate(&mk(0, 0), false);
        assert!(a.missing.iter().any(|m| m.starts_with("swap_in_rate")));
        // 30 MiB/s swap-in → High
        let pages_per_2s = 2 * 30 * MIB / 4096;
        let a = e.evaluate(&mk(2000, pages_per_2s), false);
        let sig = a.signals.iter().find(|s| s.id == "swap_in_rate").unwrap();
        assert_eq!(sig.level, PressureLevel::High);
        // After a gap the rate is not computed across it.
        let a = e.evaluate(&mk(600_000, pages_per_2s * 1000), true);
        assert!(a.signals.iter().all(|s| s.id != "swap_in_rate"));
        // Counter reset (reboot-like) yields no rate rather than garbage.
        let a = e.evaluate(&mk(602_000, 5), false);
        assert!(a.signals.iter().all(|s| s.id != "swap_in_rate"));
    }

    #[test]
    fn commit_only_used_when_enforced() {
        let mut e = eval();
        let mut s = snap(0.6);
        s.commit_used_bytes = Metric::exact(99, "t");
        s.commit_limit_bytes = Metric::exact(100, "t");
        s.commit_limit_enforced = Some(false);
        let a = e.evaluate(&s, false);
        assert!(a.signals.iter().all(|x| x.id != "commit_ratio"));
        assert_eq!(a.level, PressureLevel::Normal);
        let mut e = eval();
        s.commit_limit_enforced = Some(true);
        let a = e.evaluate(&s, false);
        assert_eq!(a.level, PressureLevel::Critical);
    }

    #[test]
    fn cgroup_limit_drives_ratio() {
        let mut e = eval();
        let mut s = snap(0.9);
        s.cgroup = Some(CgroupMemory {
            path: "/c".into(),
            limit_bytes: Some(512 * MIB),
            high_bytes: None,
            current_bytes: Some(500 * MIB),
            swap_limit_bytes: None,
            swap_current_bytes: None,
        });
        let a = e.evaluate(&s, false);
        let sig = a
            .signals
            .iter()
            .find(|x| x.id == "available_ratio")
            .unwrap();
        assert!(sig.detail.contains("cgroup"));
        assert!(sig.level >= PressureLevel::High);
    }

    #[test]
    fn native_pressure_counts() {
        let mut e = eval();
        let mut s = snap(0.6);
        s.native_pressure = Metric::exact(NativePressure::Warning, "t");
        assert_eq!(e.evaluate(&s, false).level, PressureLevel::High);
    }
}
