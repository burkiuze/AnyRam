//! The analysis engine shared by the CLI, TUI and desktop app.
//!
//! Feed it [`Sample`]s from the single sampler; ask it for the current
//! pressure, projections, growth findings, recommendations or a complete
//! [`AnalysisReport`]. Memory use is bounded by the history capacities.

use crate::history::{ProcessHistory, SystemHistory, SystemPoint, Trend};
use crate::leak::{LeakFinding, detect};
use crate::predict::{PredictionOutcome, predict};
use crate::pressure::{PressureAssessment, PressureEvaluator};
use crate::recommend::{RecommendInput, recommend};
use anyram_core::config::Config;
use anyram_core::ring::RingBuffer;
use anyram_core::source::Sample;
use anyram_core::{
    Capability, PlatformInfo, PressureLevel, ProcessSample, Recommendation, SelfUsage,
    SystemSnapshot, time::UtcTime,
};
use serde::{Deserialize, Serialize};

/// A change of the stabilised pressure level.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AlertEvent {
    pub t: UtcTime,
    pub from: PressureLevel,
    pub to: PressureLevel,
    pub explanation: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProcessView {
    #[serde(flatten)]
    pub sample: ProcessSample,
    pub trend: Option<Trend>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Observation {
    pub samples: u64,
    pub span_secs: f64,
    pub gaps: u64,
    pub interval_secs: f64,
}

/// Everything AnyRAM knows right now, as one versioned JSON document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnalysisReport {
    pub schema_version: String,
    pub kind: String,
    pub anyram_version: String,
    pub generated_at: UtcTime,
    pub platform: PlatformInfo,
    pub snapshot: SystemSnapshot,
    pub pressure: PressureAssessment,
    pub prediction: PredictionOutcome,
    /// Processes with suspected sustained growth (never "confirmed").
    pub growth: Vec<LeakFinding>,
    pub growth_candidates_tracked: usize,
    pub recommendations: Vec<Recommendation>,
    pub top_processes: Vec<ProcessView>,
    pub self_usage: Option<SelfUsage>,
    pub alerts: Vec<AlertEvent>,
    pub observation: Observation,
    pub capabilities: Vec<Capability>,
    pub notes: Vec<String>,
}

#[derive(Debug)]
pub struct Analyzer {
    config: Config,
    platform: PlatformInfo,
    pressure: PressureEvaluator,
    system: SystemHistory,
    processes: ProcessHistory,
    latest: Option<Sample>,
    latest_processes: Option<Vec<ProcessSample>>,
    assessment: Option<PressureAssessment>,
    alerts: RingBuffer<AlertEvent>,
    samples: u64,
    gaps: u64,
}

impl Analyzer {
    pub fn new(config: &Config, platform: &PlatformInfo) -> Self {
        let interval = u64::from(config.sampling.interval_secs.max(1));
        // One hour of system points at the configured interval.
        let cap = usize::try_from(3600 / interval).unwrap_or(1800).max(60);
        Self {
            config: config.clone(),
            platform: platform.clone(),
            pressure: PressureEvaluator::new(config.pressure.clone(), platform.page_size),
            system: SystemHistory::new(cap),
            processes: ProcessHistory::default(),
            latest: None,
            latest_processes: None,
            assessment: None,
            alerts: RingBuffer::new(200),
            samples: 0,
            gaps: 0,
        }
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    pub fn platform(&self) -> &PlatformInfo {
        &self.platform
    }

    /// Replace the configuration while keeping the collected history.
    /// Pressure hysteresis restarts only when the thresholds changed.
    pub fn set_config(&mut self, config: &Config) {
        if config.pressure != self.config.pressure {
            self.pressure =
                PressureEvaluator::new(config.pressure.clone(), self.platform.page_size);
            self.assessment = None;
        }
        self.config = config.clone();
    }

    /// Ingest one sample. Returns a pressure transition, if any.
    pub fn ingest(&mut self, mut sample: Sample) -> Option<AlertEvent> {
        self.samples += 1;
        if sample.gap_before {
            self.gaps += 1;
        }
        let before = self.pressure.current();
        let a = self.pressure.evaluate(&sample.system, sample.gap_before);
        self.system.push(SystemPoint::from_snapshot(
            &sample.system,
            sample.gap_before,
        ));
        if let Some(p) = sample.processes.take() {
            self.processes
                .ingest(sample.system.timestamp, &p, sample.gap_before);
            self.latest_processes = Some(p);
        }
        let event = (a.level != before && before != PressureLevel::Unknown).then(|| AlertEvent {
            t: sample.system.timestamp,
            from: before,
            to: a.level,
            explanation: a.explanation.clone(),
        });
        if let Some(e) = &event {
            self.alerts.push(e.clone());
        }
        self.assessment = Some(a);
        self.latest = Some(sample);
        event
    }

    pub fn latest_snapshot(&self) -> Option<&SystemSnapshot> {
        self.latest.as_ref().map(|s| &s.system)
    }

    pub fn latest_processes(&self) -> Option<&[ProcessSample]> {
        self.latest_processes.as_deref()
    }

    pub fn self_usage(&self) -> Option<SelfUsage> {
        self.latest.as_ref().and_then(|s| s.self_usage)
    }

    pub fn pressure(&self) -> Option<&PressureAssessment> {
        self.assessment.as_ref()
    }

    pub fn system_history(&self) -> &SystemHistory {
        &self.system
    }

    pub fn process_history(&self) -> &ProcessHistory {
        &self.processes
    }

    pub fn alerts(&self) -> Vec<AlertEvent> {
        self.alerts.iter().cloned().collect()
    }

    pub fn prediction(&self) -> PredictionOutcome {
        let pts: Vec<SystemPoint> = self.system.iter().copied().collect();
        predict(&pts, &self.config.prediction)
    }

    /// All growth analyses (suspected first).
    pub fn growth_analysis(&self) -> Vec<LeakFinding> {
        detect(&self.processes, &self.config.leak)
    }

    pub fn recommendations(&self) -> Vec<Recommendation> {
        let (Some(latest), Some(a)) = (&self.latest, &self.assessment) else {
            return Vec::new();
        };
        let leaks: Vec<LeakFinding> = self
            .growth_analysis()
            .into_iter()
            .filter(|l| l.is_suspected())
            .collect();
        recommend(&RecommendInput {
            snapshot: &latest.system,
            processes: self.latest_processes.as_deref(),
            pressure: a,
            leaks: &leaks,
            os: self.platform.os,
            self_pid: std::process::id(),
        })
    }

    pub fn top_processes(&self, n: usize) -> Vec<ProcessView> {
        let Some(list) = &self.latest_processes else {
            return Vec::new();
        };
        let mut v: Vec<&ProcessSample> = list.iter().collect();
        v.sort_by_key(|p| std::cmp::Reverse(p.memory_for_sort()));
        v.into_iter()
            .take(n)
            .map(|p| ProcessView {
                sample: p.clone(),
                trend: self.processes.trend(&p.identity),
            })
            .collect()
    }

    pub fn observation(&self) -> Observation {
        let span = match (self.system.iter().next(), self.system.iter().next_back()) {
            (Some(a), Some(b)) => b.t.millis_since(a.t) as f64 / 1000.0,
            _ => 0.0,
        };
        Observation {
            samples: self.samples,
            span_secs: span,
            gaps: self.gaps,
            interval_secs: f64::from(self.config.sampling.interval_secs),
        }
    }

    /// Build the full report. Returns `None` before the first sample.
    pub fn report(&self, capabilities: Vec<Capability>, top_n: usize) -> Option<AnalysisReport> {
        let latest = self.latest.as_ref()?;
        let pressure = self.assessment.clone()?;
        let all_growth = self.growth_analysis();
        let tracked = all_growth.len();
        let growth: Vec<LeakFinding> = all_growth
            .into_iter()
            .filter(|l| l.is_suspected())
            .collect();
        let obs = self.observation();
        let mut notes = Vec::new();
        if obs.span_secs < self.config.leak.min_duration_secs as f64 {
            notes.push(format!(
                "Observed for {:.0} s; sustained-growth detection needs at least {} s per process.",
                obs.span_secs, self.config.leak.min_duration_secs
            ));
        }
        if self.processes.untracked_unverifiable > 0 {
            notes.push(format!(
                "{} process(es) without a readable start time are excluded from history and actions.",
                self.processes.untracked_unverifiable
            ));
        }
        notes.push("Process RSS values include shared pages and must not be summed.".into());
        Some(AnalysisReport {
            schema_version: anyram_core::SCHEMA_VERSION.into(),
            kind: "analysis".into(),
            anyram_version: anyram_core::ANYRAM_VERSION.into(),
            generated_at: UtcTime::now(),
            platform: self.platform.clone(),
            snapshot: latest.system.clone(),
            pressure,
            prediction: self.prediction(),
            growth,
            growth_candidates_tracked: tracked,
            recommendations: self.recommendations(),
            top_processes: self.top_processes(top_n),
            self_usage: latest.self_usage,
            alerts: self.alerts(),
            observation: obs,
            capabilities,
            notes,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyram_core::metric::Metric;
    use anyram_core::units::{GIB, MIB};
    use anyram_core::{OsFamily, ProcessIdentity, PsiMemory};

    fn platform() -> PlatformInfo {
        PlatformInfo {
            os: OsFamily::Linux,
            os_version: None,
            kernel_version: None,
            arch: "x86_64".into(),
            logical_cpus: 4,
            page_size: Some(4096),
            adapter: "test".into(),
        }
    }

    fn sample(t: i64, avail: u64, psi: f64, procs: Vec<ProcessSample>) -> Sample {
        let mut s = SystemSnapshot::empty(UtcTime(t));
        s.total_bytes = Metric::exact(16 * GIB, "t");
        s.available_bytes = Metric::exact(avail, "t");
        s.derive_used_estimate();
        s.psi = Metric::exact(
            PsiMemory {
                some_avg10: psi,
                some_avg60: psi,
                some_avg300: psi,
                some_total_us: 0,
                full_avg10: Some(0.0),
                full_avg60: Some(0.0),
                full_avg300: Some(0.0),
                full_total_us: Some(0),
            },
            "t",
        );
        Sample {
            seq: 0,
            system: s,
            processes: Some(procs),
            self_usage: None,
            gap_before: false,
            collect_micros: 1,
        }
    }

    #[test]
    fn end_to_end_synthetic_growth_and_alerts() {
        let mut a = Analyzer::new(&Config::default(), &platform());
        let id = ProcessIdentity {
            pid: 5,
            start_time_ms: Some(0),
        };
        let mut transitions = Vec::new();
        for i in 0..700i64 {
            let mut p = ProcessSample::new(id, "leaky");
            p.rss_bytes = Some(300 * MIB + i as u64 * MIB / 8);
            p.anon_rss_bytes = Some(250 * MIB + i as u64 * MIB / 8);
            p.owned_by_current_user = Some(true);
            let psi = if (300..320).contains(&i) { 25.0 } else { 0.0 };
            if let Some(e) = a.ingest(sample(200_000 + i * 2000, 8 * GIB, psi, vec![p])) {
                transitions.push(e);
            }
        }
        // High (by PSI) and back to Normal, each after 3 samples.
        assert_eq!(transitions.len(), 2, "{transitions:?}");
        assert_eq!(transitions[0].to, PressureLevel::High);
        assert_eq!(transitions[1].to, PressureLevel::Normal);
        let report = a.report(vec![], 10).unwrap();
        assert_eq!(report.growth.len(), 1);
        assert_eq!(report.growth[0].label, crate::leak::SUSPECTED_LABEL);
        assert!(
            report
                .recommendations
                .iter()
                .any(|r| r.id == "growth.restart_when_convenient")
        );
        assert_eq!(report.top_processes[0].trend, Some(Trend::Rising));
        assert!(matches!(
            report.prediction,
            PredictionOutcome::Available { .. }
        ));
        let json = serde_json::to_value(&report).unwrap();
        assert_eq!(json["schema_version"], anyram_core::SCHEMA_VERSION);
        assert_eq!(json["kind"], "analysis");
    }

    #[test]
    fn no_report_before_first_sample() {
        let a = Analyzer::new(&Config::default(), &platform());
        assert!(a.report(vec![], 5).is_none());
        assert!(a.recommendations().is_empty());
    }
}
