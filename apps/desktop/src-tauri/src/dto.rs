//! Typed IPC payloads. The TypeScript mirror lives in
//! `apps/desktop/src/ipc/types.ts`; `contract` tests keep both in step.

use anyram_analysis::benchmark::{BenchSample, BenchmarkComparison, BenchmarkReport};
use anyram_analysis::gaming::{BackgroundProcess, CaptureComparison, WorkloadCapture};
use anyram_analysis::history::SystemPoint;
use anyram_analysis::{
    AlertEvent, LeakFinding, PredictionOutcome, PressureAssessment, ProcessView,
};
use anyram_core::config::Config;
use anyram_core::time::UtcTime;
use anyram_core::{
    Capability, PlatformInfo, PressureLevel, ProcessIdentity, ProcessMetricKind, ProcessSample,
    Recommendation, SelfUsage, SystemSnapshot,
};
use anyram_storage::StoreStats;
use serde::{Deserialize, Serialize};

/// Error returned by every command.
#[derive(Debug, Clone, Serialize)]
pub struct IpcError {
    /// Stable machine-readable code: `invalid_input`, `not_found`,
    /// `unavailable`, `storage`, `io`, `busy`.
    pub code: &'static str,
    pub message: String,
}

impl IpcError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new("invalid_input", message)
    }
}

pub type IpcResult<T> = Result<T, IpcError>;

#[derive(Debug, Clone, Serialize)]
pub struct AlertPayload {
    pub t: UtcTime,
    pub from: PressureLevel,
    pub to: PressureLevel,
    pub explanation: String,
}

impl From<AlertEvent> for AlertPayload {
    fn from(e: AlertEvent) -> Self {
        Self {
            t: e.t,
            from: e.from,
            to: e.to,
            explanation: e.explanation,
        }
    }
}

/// The only pushed event. Pages pull details with commands.
#[derive(Debug, Clone, Serialize)]
pub struct TickPayload {
    pub seq: u64,
    pub t: UtcTime,
    pub gap_before: bool,
    pub level: Option<PressureLevel>,
    pub alert: Option<AlertPayload>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AppInfo {
    pub anyram_version: String,
    pub schema_version: String,
    pub platform: PlatformInfo,
    pub capabilities: Vec<Capability>,
    pub config_path: Option<String>,
    pub config_error: Option<String>,
    pub database_path: Option<String>,
    pub self_pid: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct SamplerStatus {
    pub interval_ms: u64,
    pub paused: bool,
    pub visible: bool,
    pub produced: u64,
    pub dropped: u64,
    pub gaps: u64,
    pub last_collect_micros: u64,
    pub last_sample_at: Option<UtcTime>,
}

#[derive(Debug, Clone, Serialize)]
pub struct HistoryStatus {
    pub enabled: bool,
    pub writing: bool,
    pub written: u64,
    pub lost: u64,
    pub degraded: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Overview {
    pub snapshot: Option<SystemSnapshot>,
    pub pressure: Option<PressureAssessment>,
    pub prediction: PredictionOutcome,
    /// Downsampled for charting (≤ `max_points`), oldest first.
    pub history: Vec<SystemPoint>,
    pub window_secs: u64,
    pub top_processes: Vec<ProcessView>,
    pub self_usage: Option<SelfUsage>,
    pub sampler: SamplerStatus,
    pub history_status: HistoryStatus,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProcessesPayload {
    pub timestamp: Option<UtcTime>,
    pub processes: Vec<ProcessView>,
    /// Processes skipped because their start time is unreadable (never targeted).
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProcessDetail {
    /// Fresh measurement including expensive metrics where available.
    pub sample: Option<ProcessSample>,
    /// Why `sample` is missing (exited, PID reused, access denied).
    pub error: Option<String>,
    pub metric: Option<ProcessMetricKind>,
    /// `(t_ms, bytes)` of the tracked growth metric, downsampled.
    pub series: Vec<(i64, u64)>,
    pub growth: Option<LeakFinding>,
}

#[derive(Debug, Clone, Serialize)]
pub struct HealthPayload {
    pub pressure: Option<PressureAssessment>,
    pub prediction: PredictionOutcome,
    /// All tracked processes, suspected growth first.
    pub growth: Vec<LeakFinding>,
    pub alerts: Vec<AlertEvent>,
    pub observed_secs: f64,
    pub min_duration_secs: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct RecommendationsPayload {
    pub generated_at: UtcTime,
    pub pressure_level: Option<PressureLevel>,
    pub recommendations: Vec<Recommendation>,
    /// Always `false`: AnyRAM never applies actions on its own.
    pub automatic_actions: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct TrendPoint {
    pub t: UtcTime,
    pub used_avg: Option<u64>,
    pub used_max: Option<u64>,
    pub available_min: Option<u64>,
    pub swap_max: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TrendPayload {
    pub hours: u32,
    pub points: Vec<TrendPoint>,
    pub source: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct HistoryStatsPayload {
    pub stats: Option<StoreStats>,
    pub status: HistoryStatus,
    pub retention_days: u32,
    pub quota_mib: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExportResult {
    pub paths: Vec<String>,
    pub warning: String,
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ExportFormat {
    Json,
    Csv,
}

#[derive(Debug, Clone, Serialize)]
pub struct BenchProgress {
    pub target: ProcessIdentity,
    pub name: String,
    pub started_at: UtcTime,
    pub interval_ms: u64,
    pub duration_secs: u64,
    pub elapsed_secs: f64,
    pub samples: Vec<BenchSample>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DeveloperStatus {
    pub watched: Option<ProcessDetail>,
    pub watched_identity: Option<ProcessIdentity>,
    pub running: Option<BenchProgress>,
    pub last_report: Option<BenchmarkReport>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct BenchmarkRequest {
    pub pid: u32,
    pub start_time_ms: Option<i64>,
    pub duration_secs: u64,
    pub interval_ms: u64,
}

/// Untagged: each variant already carries its own `kind`
/// (`benchmark_comparison` or `workload_comparison`).
#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum ComparisonPayload {
    Benchmark(BenchmarkComparison),
    WorkloadCapture(CaptureComparison),
}

#[derive(Debug, Clone, Serialize)]
pub struct CaptureStatus {
    pub label: String,
    pub workload: Vec<String>,
    pub started: UtcTime,
}

#[derive(Debug, Clone, Serialize)]
pub struct GamingStatus {
    pub background: Vec<BackgroundProcess>,
    pub workload_running: Vec<String>,
    pub active: Option<CaptureStatus>,
    pub captures: Vec<WorkloadCapture>,
    pub comparison: Option<CaptureComparison>,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CaptureRequest {
    pub label: String,
    pub workload: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ConfigPayload {
    pub config: Config,
    pub path: Option<String>,
    pub error: Option<String>,
}
