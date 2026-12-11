//! Developer Mode benchmark reports: summaries and comparisons.

use crate::export::{csv_num, csv_text};
use crate::stats::{median, theil_sen};
use anyram_core::{ProcessMetricKind, time::UtcTime};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BenchSample {
    /// Milliseconds since the benchmark started (monotonic clock).
    pub t_ms: u64,
    pub rss_bytes: Option<u64>,
    /// Value of `summary.metric` (private/anonymous where available).
    pub growth_metric_bytes: Option<u64>,
    pub pss_bytes: Option<u64>,
    pub cpu_percent: Option<f32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Distribution {
    pub start: u64,
    pub end: u64,
    pub median: u64,
    pub p95: u64,
    pub peak: u64,
    pub samples: usize,
}

impl Distribution {
    pub fn from_values(values: &[u64]) -> Option<Self> {
        if values.is_empty() {
            return None;
        }
        let mut sorted = values.to_vec();
        sorted.sort_unstable();
        let p95_idx = ((sorted.len() as f64 * 0.95).ceil() as usize)
            .saturating_sub(1)
            .min(sorted.len() - 1);
        let f: Vec<f64> = values.iter().map(|v| *v as f64).collect();
        Some(Self {
            start: values[0],
            end: values[values.len() - 1],
            median: median(&f).unwrap_or(0.0) as u64,
            p95: sorted[p95_idx],
            peak: sorted[sorted.len() - 1],
            samples: values.len(),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BenchmarkSummary {
    pub sample_count: usize,
    pub duration_secs: f64,
    pub metric: Option<ProcessMetricKind>,
    pub rss: Option<Distribution>,
    pub growth_metric: Option<Distribution>,
    pub pss: Option<Distribution>,
    pub cpu_median_percent: Option<f32>,
    pub cpu_peak_percent: Option<f32>,
    /// Robust growth rate of the growth metric, bytes/second.
    pub growth_rate_bytes_per_sec: Option<f64>,
}

pub fn summarize(samples: &[BenchSample], metric: Option<ProcessMetricKind>) -> BenchmarkSummary {
    let rss: Vec<u64> = samples.iter().filter_map(|s| s.rss_bytes).collect();
    let gm: Vec<u64> = samples
        .iter()
        .filter_map(|s| s.growth_metric_bytes)
        .collect();
    let pss: Vec<u64> = samples.iter().filter_map(|s| s.pss_bytes).collect();
    let cpu: Vec<f64> = samples
        .iter()
        .filter_map(|s| s.cpu_percent.map(f64::from))
        .collect();
    let pts: Vec<(f64, f64)> = samples
        .iter()
        .filter_map(|s| Some((s.t_ms as f64 / 1000.0, s.growth_metric_bytes? as f64)))
        .collect();
    BenchmarkSummary {
        sample_count: samples.len(),
        duration_secs: match (samples.first(), samples.last()) {
            (Some(a), Some(b)) => (b.t_ms.saturating_sub(a.t_ms)) as f64 / 1000.0,
            _ => 0.0,
        },
        metric,
        rss: Distribution::from_values(&rss),
        growth_metric: Distribution::from_values(&gm),
        pss: Distribution::from_values(&pss),
        cpu_median_percent: median(&cpu).map(|v| v as f32),
        cpu_peak_percent: cpu.iter().copied().reduce(f64::max).map(|v| v as f32),
        growth_rate_bytes_per_sec: if pts.len() >= 5 {
            theil_sen(&pts)
        } else {
            None
        },
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EndReason {
    DurationElapsed,
    TargetExited,
    Interrupted,
    /// The duration elapsed and AnyRAM terminated the child it launched,
    /// because `--kill-on-timeout` was given explicitly.
    TimeoutKilled,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BenchTarget {
    pub pid: u32,
    pub start_time_ms: Option<i64>,
    pub name: String,
    pub launched_by_anyram: bool,
    /// Executable name only; arguments are not recorded.
    pub program: Option<String>,
    pub arg_count: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BenchEnvironment {
    pub os: String,
    pub os_version: Option<String>,
    pub arch: String,
    pub logical_cpus: usize,
    pub total_memory_bytes: Option<u64>,
    pub adapter: String,
    pub anyram_version: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BenchmarkReport {
    pub schema_version: String,
    pub kind: String,
    pub generated_at: UtcTime,
    pub started_at: UtcTime,
    pub target: BenchTarget,
    pub interval_ms: u64,
    pub requested_duration_secs: f64,
    pub end_reason: EndReason,
    pub exit_code: Option<i32>,
    pub environment: BenchEnvironment,
    pub summary: BenchmarkSummary,
    pub samples: Vec<BenchSample>,
    pub notes: Vec<String>,
}

impl BenchmarkReport {
    /// Samples as CSV (header + one row per sample).
    pub fn to_csv(&self) -> String {
        let mut out =
            String::from("t_ms,target_name,rss_bytes,growth_metric_bytes,pss_bytes,cpu_percent\n");
        let name = csv_text(&self.target.name);
        for s in &self.samples {
            out.push_str(&format!(
                "{},{},{},{},{},{}\n",
                s.t_ms,
                name,
                csv_num(s.rss_bytes),
                csv_num(s.growth_metric_bytes),
                csv_num(s.pss_bytes),
                csv_num(s.cpu_percent.map(|c| format!("{c:.2}")))
            ));
        }
        out
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ComparisonRow {
    pub metric: String,
    pub unit: String,
    pub a: Option<f64>,
    pub b: Option<f64>,
    pub delta: Option<f64>,
    pub delta_percent: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BenchmarkComparison {
    pub schema_version: String,
    pub kind: String,
    pub a_label: String,
    pub b_label: String,
    pub rows: Vec<ComparisonRow>,
    /// Differences in conditions that make the comparison less reliable.
    pub warnings: Vec<String>,
}

pub fn row(metric: &str, unit: &str, a: Option<f64>, b: Option<f64>) -> ComparisonRow {
    let delta = match (a, b) {
        (Some(a), Some(b)) => Some(b - a),
        _ => None,
    };
    let delta_percent = match (a, delta) {
        (Some(a), Some(d)) if a.abs() > f64::EPSILON => Some(d / a * 100.0),
        _ => None,
    };
    ComparisonRow {
        metric: metric.into(),
        unit: unit.into(),
        a,
        b,
        delta,
        delta_percent,
    }
}

pub fn compare(
    a: &BenchmarkReport,
    b: &BenchmarkReport,
    a_label: &str,
    b_label: &str,
) -> BenchmarkComparison {
    let d = |r: &BenchmarkReport,
             f: fn(&Distribution) -> u64,
             which: fn(&BenchmarkSummary) -> &Option<Distribution>| {
        which(&r.summary).as_ref().map(|x| f(x) as f64)
    };
    let rows = vec![
        row(
            "rss_peak",
            "bytes",
            d(a, |x| x.peak, |s| &s.rss),
            d(b, |x| x.peak, |s| &s.rss),
        ),
        row(
            "rss_median",
            "bytes",
            d(a, |x| x.median, |s| &s.rss),
            d(b, |x| x.median, |s| &s.rss),
        ),
        row(
            "rss_p95",
            "bytes",
            d(a, |x| x.p95, |s| &s.rss),
            d(b, |x| x.p95, |s| &s.rss),
        ),
        row(
            "growth_metric_peak",
            "bytes",
            d(a, |x| x.peak, |s| &s.growth_metric),
            d(b, |x| x.peak, |s| &s.growth_metric),
        ),
        row(
            "growth_metric_median",
            "bytes",
            d(a, |x| x.median, |s| &s.growth_metric),
            d(b, |x| x.median, |s| &s.growth_metric),
        ),
        row(
            "pss_peak",
            "bytes",
            d(a, |x| x.peak, |s| &s.pss),
            d(b, |x| x.peak, |s| &s.pss),
        ),
        row(
            "growth_rate",
            "bytes/s",
            a.summary.growth_rate_bytes_per_sec,
            b.summary.growth_rate_bytes_per_sec,
        ),
        row(
            "cpu_median",
            "percent",
            a.summary.cpu_median_percent.map(f64::from),
            b.summary.cpu_median_percent.map(f64::from),
        ),
        row(
            "duration",
            "seconds",
            Some(a.summary.duration_secs),
            Some(b.summary.duration_secs),
        ),
        row(
            "samples",
            "count",
            Some(a.summary.sample_count as f64),
            Some(b.summary.sample_count as f64),
        ),
    ];
    let mut warnings = Vec::new();
    if a.environment.os != b.environment.os || a.environment.arch != b.environment.arch {
        warnings.push("reports come from different operating systems or architectures".into());
    }
    if a.environment.total_memory_bytes != b.environment.total_memory_bytes {
        warnings.push("reports come from machines with different amounts of RAM".into());
    }
    if a.interval_ms != b.interval_ms {
        warnings.push(format!(
            "sampling intervals differ ({} ms vs {} ms); peaks may not be comparable",
            a.interval_ms, b.interval_ms
        ));
    }
    if a.summary.metric != b.summary.metric {
        warnings.push("growth metrics differ between reports".into());
    }
    if (a.summary.duration_secs - b.summary.duration_secs).abs()
        > a.summary.duration_secs.max(1.0) * 0.2
    {
        warnings.push("observation durations differ by more than 20%".into());
    }
    BenchmarkComparison {
        schema_version: anyram_core::SCHEMA_VERSION.into(),
        kind: "benchmark_comparison".into(),
        a_label: a_label.into(),
        b_label: b_label.into(),
        rows,
        warnings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn samples(f: impl Fn(u64) -> u64, n: u64) -> Vec<BenchSample> {
        (0..n)
            .map(|i| BenchSample {
                t_ms: i * 1000,
                rss_bytes: Some(f(i) + 10),
                growth_metric_bytes: Some(f(i)),
                pss_bytes: None,
                cpu_percent: Some(i as f32),
            })
            .collect()
    }

    fn report(s: Vec<BenchSample>) -> BenchmarkReport {
        BenchmarkReport {
            schema_version: "1.0".into(),
            kind: "benchmark".into(),
            generated_at: UtcTime(0),
            started_at: UtcTime(0),
            target: BenchTarget {
                pid: 1,
                start_time_ms: Some(1),
                name: "=evil".into(),
                launched_by_anyram: true,
                program: Some("prog".into()),
                arg_count: Some(0),
            },
            interval_ms: 1000,
            requested_duration_secs: 10.0,
            end_reason: EndReason::DurationElapsed,
            exit_code: None,
            environment: BenchEnvironment {
                os: "linux".into(),
                os_version: None,
                arch: "x86_64".into(),
                logical_cpus: 4,
                total_memory_bytes: Some(100),
                adapter: "t".into(),
                anyram_version: "0".into(),
            },
            summary: summarize(&s, Some(ProcessMetricKind::Anon)),
            samples: s,
            notes: vec![],
        }
    }

    #[test]
    fn summary_constant_vs_growing() {
        let flat = summarize(&samples(|_| 1000, 20), None);
        assert_eq!(flat.growth_rate_bytes_per_sec, Some(0.0));
        assert_eq!(flat.rss.as_ref().unwrap().peak, 1010);
        let grow = summarize(&samples(|i| 1000 + i * 100, 20), None);
        assert!((grow.growth_rate_bytes_per_sec.unwrap() - 100.0).abs() < 1e-6);
        let g = grow.growth_metric.unwrap();
        assert_eq!((g.start, g.end, g.peak), (1000, 2900, 2900));
        assert_eq!(grow.duration_secs, 19.0);
        assert_eq!(grow.cpu_peak_percent, Some(19.0));
    }

    #[test]
    fn empty_summary_has_no_fake_values() {
        let s = summarize(&[], None);
        assert!(s.rss.is_none());
        assert!(s.growth_rate_bytes_per_sec.is_none());
        assert!(s.cpu_median_percent.is_none());
    }

    #[test]
    fn p95_index() {
        let d = Distribution::from_values(&(1..=100).collect::<Vec<u64>>()).unwrap();
        assert_eq!(d.p95, 95);
        assert_eq!(d.median, 50);
    }

    #[test]
    fn comparison_and_warnings() {
        let a = report(samples(|_| 1000, 20));
        let mut b = report(samples(|i| 1000 + i * 100, 20));
        b.interval_ms = 2000;
        let c = compare(&a, &b, "a", "b");
        let peak = c.rows.iter().find(|r| r.metric == "rss_peak").unwrap();
        assert_eq!(peak.delta, Some(1900.0));
        assert!(c.warnings.iter().any(|w| w.contains("intervals")));
    }

    #[test]
    fn csv_is_injection_safe() {
        let r = report(samples(|_| 1, 2));
        let csv = r.to_csv();
        assert!(csv.lines().nth(1).unwrap().contains(",'=evil,"));
        assert_eq!(csv.lines().count(), 3);
    }
}
