// TypeScript mirror of the Rust IPC payloads (src-tauri/src/dto.rs and the
// anyram-core / anyram-analysis types they embed). Bytes are integers;
// timestamps are RFC 3339 UTC strings. `null` always means "not available"
// and is never the same as zero.

export type Availability =
  | "available"
  | "unsupported"
  | "permission_denied"
  | "not_collected"
  | "error";

export type Quality = "exact" | "derived" | "estimated";

export interface Metric<T> {
  value: T | null;
  status: Availability;
  source?: string;
  quality?: Quality;
  reason?: string;
}

export type PressureLevel = "unknown" | "normal" | "elevated" | "high" | "critical";
export type Severity = "info" | "warning" | "critical";
export type Confidence = "low" | "medium" | "high";
export type ProcessMetricKind = "rss" | "anon" | "private_commit" | "pss" | "uss";
export type AccessStatus = "full" | "partial" | "denied";
export type Trend = "rising" | "stable" | "falling";

export interface PlatformInfo {
  os: "linux" | "windows" | "macos" | "other";
  os_version: string | null;
  kernel_version: string | null;
  arch: string;
  logical_cpus: number;
  page_size: number | null;
  adapter: string;
}

export interface Capability {
  name: string;
  status: Availability;
  source?: string;
  reason?: string;
}

export interface PsiMemory {
  some_avg10: number;
  some_avg60: number;
  some_avg300: number;
  some_total_us: number;
  full_avg10: number;
  full_avg60: number;
  full_avg300: number;
  full_total_us: number;
}

export interface CgroupMemory {
  path: string;
  limit_bytes: number | null;
  high_bytes: number | null;
  current_bytes: number | null;
  swap_limit_bytes: number | null;
  swap_current_bytes: number | null;
}

export interface SystemSnapshot {
  timestamp: string;
  total_bytes: Metric<number>;
  available_bytes: Metric<number>;
  free_bytes: Metric<number>;
  cache_bytes: Metric<number>;
  used_estimate_bytes: Metric<number>;
  swap_total_bytes: Metric<number>;
  swap_used_bytes: Metric<number>;
  commit_used_bytes: Metric<number>;
  commit_limit_bytes: Metric<number>;
  commit_limit_enforced: boolean | null;
  compressed_bytes: Metric<number>;
  psi: Metric<PsiMemory>;
  native_pressure: Metric<unknown>;
  paging: Metric<{ swap_in_pages: number; swap_out_pages: number; major_faults: number | null }>;
  cgroup: CgroupMemory | null;
  process_count: number | null;
}

export interface ProcessIdentity {
  pid: number;
  start_time_ms: number | null;
}

export interface ProcessSample {
  identity: ProcessIdentity;
  parent_pid: number | null;
  name: string;
  rss_bytes: number | null;
  virtual_bytes: number | null;
  anon_rss_bytes: number | null;
  swap_bytes: number | null;
  private_commit_bytes: number | null;
  private_working_set_bytes: number | null;
  pss_bytes: number | null;
  uss_bytes: number | null;
  page_faults: number | null;
  cpu_percent: number | null;
  status: string | null;
  owned_by_current_user: boolean | null;
  access: AccessStatus;
}

export interface ProcessView extends ProcessSample {
  trend: Trend | null;
}

export interface PressureSignal {
  id: string;
  value: number;
  unit: string;
  level: PressureLevel;
  detail: string;
}

export interface PressureAssessment {
  level: PressureLevel;
  raw_level: PressureLevel;
  signals: PressureSignal[];
  missing: string[];
  explanation: string;
  capped_single_signal: boolean;
}

export interface Projection {
  horizon_secs: number;
  at: string;
  used_bytes: number;
  used_low_bytes: number;
  used_high_bytes: number;
  available_bytes: number | null;
}

export type PredictionOutcome =
  | {
      status: "available";
      slope_bytes_per_sec: number;
      window_secs: number;
      samples: number;
      projections: Projection[];
      assumptions: string[];
    }
  | { status: "unavailable"; reason: string };

export interface SystemPoint {
  t: string;
  total: number | null;
  available: number | null;
  used_estimate: number | null;
  cache: number | null;
  swap_used: number | null;
  gap_before: boolean;
}

export interface SelfUsage {
  pid: number;
  rss_bytes: number | null;
  cpu_percent: number | null;
}

export interface SamplerStatus {
  interval_ms: number;
  paused: boolean;
  visible: boolean;
  produced: number;
  dropped: number;
  gaps: number;
  last_collect_micros: number;
  last_sample_at: string | null;
}

export interface HistoryStatus {
  enabled: boolean;
  writing: boolean;
  written: number;
  lost: number;
  degraded: boolean;
  error: string | null;
}

export interface Overview {
  snapshot: SystemSnapshot | null;
  pressure: PressureAssessment | null;
  prediction: PredictionOutcome;
  history: SystemPoint[];
  window_secs: number;
  top_processes: ProcessView[];
  self_usage: SelfUsage | null;
  sampler: SamplerStatus;
  history_status: HistoryStatus;
}

export interface ProcessesPayload {
  timestamp: string | null;
  processes: ProcessView[];
  note: string | null;
}

export type LeakVerdict =
  | { verdict: "suspected_sustained_growth" }
  | { verdict: "no_sustained_growth"; reason: string }
  | { verdict: "insufficient_data"; reason: string };

export type LeakFinding = LeakVerdict & {
  identity: ProcessIdentity;
  name: string;
  label: string;
  metric: ProcessMetricKind;
  samples: number;
  duration_secs: number;
  start_bytes: number | null;
  end_bytes: number | null;
  growth_bytes: number | null;
  rate_bytes_per_sec: number | null;
  rate_mib_per_min: number | null;
  confidence: Confidence | null;
  evidence: string[];
  limitations: string[];
};

export interface ProcessDetail {
  sample: ProcessSample | null;
  error: string | null;
  metric: ProcessMetricKind | null;
  series: [number, number][];
  growth: LeakFinding | null;
}

export interface AlertEvent {
  t: string;
  from: PressureLevel;
  to: PressureLevel;
  explanation: string;
}

export interface HealthPayload {
  pressure: PressureAssessment | null;
  prediction: PredictionOutcome;
  growth: LeakFinding[];
  alerts: AlertEvent[];
  observed_secs: number;
  min_duration_secs: number;
}

export interface SuggestedAction {
  kind: string;
  description: string;
  target: ProcessIdentity | null;
  may_lose_data: boolean;
  automatic: boolean;
}

export interface Recommendation {
  id: string;
  severity: Severity;
  title: string;
  evidence: string[];
  explanation: string;
  action?: SuggestedAction | null;
  limitations: string[];
  expected_benefit?: string | null;
}

export interface RecommendationsPayload {
  generated_at: string;
  pressure_level: PressureLevel | null;
  recommendations: Recommendation[];
  automatic_actions: false;
}

export interface TrendPoint {
  t: string;
  used_avg: number | null;
  used_max: number | null;
  available_min: number | null;
  swap_max: number | null;
}

export interface TrendPayload {
  hours: number;
  points: TrendPoint[];
  source: string;
}

export interface StoreStats {
  path: string | null;
  schema_version: number;
  system_samples: number;
  system_minutes: number;
  process_samples: number;
  alerts: number;
  gaps: number;
  oldest: string | null;
  newest: string | null;
  size_bytes: number;
}

export interface HistoryStatsPayload {
  stats: StoreStats | null;
  status: HistoryStatus;
  retention_days: number;
  quota_mib: number;
}

export interface ExportResult {
  paths: string[];
  warning: string;
}

export type ExportFormat = "json" | "csv";

export interface BenchSample {
  t_ms: number;
  rss_bytes: number | null;
  growth_metric_bytes: number | null;
  pss_bytes: number | null;
  cpu_percent: number | null;
}

export interface Distribution {
  start: number;
  end: number;
  median: number;
  p95: number;
  peak: number;
  samples: number;
}

export interface BenchmarkSummary {
  sample_count: number;
  duration_secs: number;
  metric: ProcessMetricKind | null;
  rss: Distribution | null;
  growth_metric: Distribution | null;
  pss: Distribution | null;
  cpu_median_percent: number | null;
  cpu_peak_percent: number | null;
  growth_rate_bytes_per_sec: number | null;
}

export type EndReason = "duration_elapsed" | "target_exited" | "interrupted" | "timeout_killed";

export interface BenchmarkReport {
  schema_version: string;
  kind: "benchmark";
  generated_at: string;
  started_at: string;
  target: {
    pid: number;
    start_time_ms: number | null;
    name: string;
    launched_by_anyram: boolean;
    program: string | null;
    arg_count: number | null;
  };
  interval_ms: number;
  requested_duration_secs: number;
  end_reason: EndReason;
  exit_code: number | null;
  environment: Record<string, unknown>;
  summary: BenchmarkSummary;
  samples: BenchSample[];
  notes: string[];
}

export interface BenchProgress {
  target: ProcessIdentity;
  name: string;
  started_at: string;
  interval_ms: number;
  duration_secs: number;
  elapsed_secs: number;
  samples: BenchSample[];
}

export interface DeveloperStatus {
  watched: ProcessDetail | null;
  watched_identity: ProcessIdentity | null;
  running: BenchProgress | null;
  last_report: BenchmarkReport | null;
}

export interface BenchmarkRequest {
  pid: number;
  start_time_ms: number | null;
  duration_secs: number;
  interval_ms: number;
}

export interface ComparisonRow {
  metric: string;
  unit: string;
  a: number | null;
  b: number | null;
  delta: number | null;
  delta_percent: number | null;
}

export interface BackgroundProcess {
  pid: number;
  start_time_ms: number | null;
  name: string;
  rss_bytes: number | null;
  cpu_percent: number | null;
}

export interface CaptureSystem {
  total_bytes: number | null;
  available_min_bytes: number | null;
  available_median_bytes: number | null;
  used_median_bytes: number | null;
  swap_used_max_bytes: number | null;
  pressure_levels: Record<string, number>;
}

export interface WorkloadCapture {
  schema_version: string;
  kind: "workload_capture";
  label: string;
  workload: string[];
  captured_at: string;
  observation_secs: number;
  interval_ms: number;
  samples: number;
  process_count: number | null;
  system: CaptureSystem;
  background: BackgroundProcess[];
  workload_rss_bytes: number | null;
  notes: string[];
}

export interface CaptureComparison {
  schema_version: string;
  kind: "workload_comparison";
  before: string;
  after: string;
  rows: ComparisonRow[];
  caveats: string[];
}

export interface BenchmarkComparison {
  schema_version: string;
  kind: "benchmark_comparison";
  a_label: string;
  b_label: string;
  rows: ComparisonRow[];
  warnings: string[];
}

export type ComparisonPayload = BenchmarkComparison | CaptureComparison;

export interface CaptureStatus {
  label: string;
  workload: string[];
  started: string;
}

export interface GamingStatus {
  background: BackgroundProcess[];
  workload_running: string[];
  active: CaptureStatus | null;
  captures: WorkloadCapture[];
  comparison: CaptureComparison | null;
  notes: string[];
}

export interface CaptureRequest {
  label: string;
  workload: string[];
}

export type Theme = "system" | "dark" | "light";
export type Language = "en" | "tr";

export interface Config {
  sampling: {
    interval_secs: number;
    deep_interval_secs: number;
    low_power_interval_secs: number;
  };
  history: {
    enabled: boolean;
    retention_days: number;
    raw_system_retention_hours: number;
    process_retention_hours: number;
    processes_per_sample: number;
    quota_mib: number;
  };
  pressure: {
    available_ratio: [number, number, number];
    psi_some_avg10: [number, number, number];
    psi_full_avg10: [number, number, number];
    commit_ratio: [number, number, number];
    swap_in_bytes_per_sec: [number, number, number];
    consecutive_samples: number;
    hysteresis_margin: number;
  };
  leak: Record<string, number>;
  prediction: Record<string, unknown>;
  ui: {
    theme: Theme;
    language: Language;
    close_behavior: string;
    privacy_notice_acknowledged: boolean;
  };
}

export interface ConfigPayload {
  config: Config;
  path: string | null;
  error: string | null;
}

export interface AppInfo {
  anyram_version: string;
  schema_version: string;
  platform: PlatformInfo;
  capabilities: Capability[];
  config_path: string | null;
  config_error: string | null;
  database_path: string | null;
  self_pid: number;
}

export interface TickPayload {
  seq: number;
  t: string;
  gap_before: boolean;
  level: PressureLevel | null;
  alert: AlertEvent | null;
}

export interface IpcError {
  code: string;
  message: string;
}
