import type {
  AppInfo,
  BenchmarkRequest,
  BenchProgress,
  CaptureRequest,
  ComparisonPayload,
  Config,
  ConfigPayload,
  DeveloperStatus,
  ExportFormat,
  ExportResult,
  GamingStatus,
  HealthPayload,
  HistoryStatsPayload,
  IpcError,
  Overview,
  ProcessDetail,
  ProcessesPayload,
  RecommendationsPayload,
  SamplerStatus,
  TickPayload,
  TrendPayload,
} from "./types";

/** Everything the UI may ask of the backend. One implementation talks to
 *  the Rust engine over Tauri IPC; the other is a clearly labelled demo
 *  used only by `npm run dev` in a plain browser. */
export interface Backend {
  readonly kind: "tauri" | "demo";
  appInfo(): Promise<AppInfo>;
  overview(windowSecs: number, top: number): Promise<Overview>;
  processes(): Promise<ProcessesPayload>;
  inspectProcess(pid: number, startTimeMs: number | null): Promise<ProcessDetail>;
  health(): Promise<HealthPayload>;
  recommendations(): Promise<RecommendationsPayload>;
  setPaused(paused: boolean): Promise<SamplerStatus>;
  setVisible(visible: boolean): Promise<void>;
  getConfig(): Promise<ConfigPayload>;
  saveConfig(config: Config): Promise<ConfigPayload>;
  acknowledgePrivacy(): Promise<ConfigPayload>;
  historyStats(): Promise<HistoryStatsPayload>;
  historyDelete(confirm: boolean): Promise<HistoryStatsPayload>;
  historyExport(format: ExportFormat): Promise<ExportResult>;
  historyTrend(hours: number): Promise<TrendPayload>;
  exportReport(): Promise<ExportResult>;
  developerStatus(): Promise<DeveloperStatus>;
  watchProcess(pid: number | null, startTimeMs: number | null): Promise<DeveloperStatus>;
  startBenchmark(request: BenchmarkRequest): Promise<BenchProgress>;
  stopBenchmark(): Promise<DeveloperStatus>;
  exportBenchmark(format: ExportFormat): Promise<ExportResult>;
  compareReports(a: string, b: string, aLabel: string, bLabel: string): Promise<ComparisonPayload>;
  gamingStatus(workload: string[]): Promise<GamingStatus>;
  startCapture(request: CaptureRequest): Promise<GamingStatus>;
  stopCapture(): Promise<GamingStatus>;
  exportCapture(index: number): Promise<ExportResult>;
  /** Subscribe to sample ticks; returns an unsubscribe function. */
  onTick(cb: (tick: TickPayload) => void): () => void;
}

export function isIpcError(e: unknown): e is IpcError {
  return (
    typeof e === "object" &&
    e !== null &&
    typeof (e as IpcError).code === "string" &&
    typeof (e as IpcError).message === "string"
  );
}

export function errorMessage(e: unknown): string {
  if (isIpcError(e)) return e.message;
  if (e instanceof Error) return e.message;
  return String(e);
}
