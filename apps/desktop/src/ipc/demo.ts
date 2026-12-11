// DEMO backend: synthetic values for UI development in a plain browser
// (`npm run dev` without Tauri). The UI shows a permanent "Demo data"
// banner whenever this backend is active, and production builds never
// include it (see ipc/index.ts).

import type { Backend } from "./api";
import type * as T from "./types";

const GIB = 1024 ** 3;
const MIB = 1024 ** 2;
const TOTAL = 16 * GIB;

function metric(value: number | null, source = "demo", quality: T.Quality = "exact"): T.Metric<number> {
  return value === null
    ? { value: null, status: "unsupported", reason: "not available in the demo" }
    : { value, status: "available", source, quality };
}

const NAMES = ["browser", "editor", "chat", "music", "compiler", "database", "terminal", "photo-tool", "mail", "sync"];

interface DemoState {
  start: number;
  seq: number;
  paused: boolean;
  config: T.Config;
  captures: T.WorkloadCapture[];
  active: T.CaptureStatus | null;
  watched: T.ProcessIdentity | null;
}

function defaultConfig(): T.Config {
  return {
    sampling: { interval_secs: 2, deep_interval_secs: 30, low_power_interval_secs: 10 },
    history: {
      enabled: true,
      retention_days: 7,
      raw_system_retention_hours: 24,
      process_retention_hours: 24,
      processes_per_sample: 50,
      quota_mib: 100,
    },
    pressure: {
      available_ratio: [0.2, 0.1, 0.05],
      psi_some_avg10: [5, 15, 30],
      psi_full_avg10: [1, 5, 15],
      commit_ratio: [0.8, 0.9, 0.97],
      swap_in_bytes_per_sec: [MIB, 10 * MIB, 50 * MIB],
      consecutive_samples: 3,
      hysteresis_margin: 0.15,
    },
    leak: {},
    prediction: {},
    ui: { theme: "system", language: "en", close_behavior: "quit", privacy_notice_acknowledged: false },
  };
}

function usedAt(t: number): number {
  const s = t / 1000;
  return 7.2 * GIB + Math.sin(s / 40) * 0.6 * GIB + Math.sin(s / 7) * 0.08 * GIB;
}

function processesAt(t: number, start: number): T.ProcessView[] {
  return NAMES.map((name, i) => {
    const base = (NAMES.length - i) * 180 * MIB;
    const grow = name === "chat" ? ((t - start) / 1000) * 40 * 1024 : 0;
    const rss = Math.round(base + grow + Math.sin(t / 5000 + i) * 8 * MIB);
    return {
      identity: { pid: 1000 + i * 37, start_time_ms: start - i * 60_000 },
      parent_pid: 1,
      name,
      rss_bytes: rss,
      virtual_bytes: rss * 4,
      anon_rss_bytes: Math.round(rss * 0.7),
      swap_bytes: 0,
      private_commit_bytes: null,
      private_working_set_bytes: null,
      pss_bytes: null,
      uss_bytes: null,
      page_faults: null,
      cpu_percent: Math.abs(Math.sin(t / 3000 + i)) * (i === 0 ? 12 : 3),
      status: "sleeping",
      owned_by_current_user: true,
      access: "full",
      trend: name === "chat" ? "rising" : "stable",
    };
  });
}

function snapshotAt(t: number): T.SystemSnapshot {
  const used = usedAt(t);
  const cache = 3.1 * GIB;
  return {
    timestamp: new Date(t).toISOString(),
    total_bytes: metric(TOTAL),
    available_bytes: metric(TOTAL - used),
    free_bytes: metric(TOTAL - used - cache),
    cache_bytes: metric(cache, "demo", "derived"),
    used_estimate_bytes: metric(used, "demo", "derived"),
    swap_total_bytes: metric(4 * GIB),
    swap_used_bytes: metric(220 * MIB, "demo", "derived"),
    commit_used_bytes: metric(used * 1.3),
    commit_limit_bytes: metric(TOTAL + 4 * GIB),
    commit_limit_enforced: false,
    compressed_bytes: metric(null),
    psi: {
      value: {
        some_avg10: 0.4,
        some_avg60: 0.2,
        some_avg300: 0.1,
        some_total_us: 0,
        full_avg10: 0,
        full_avg60: 0,
        full_avg300: 0,
        full_total_us: 0,
      },
      status: "available",
      source: "demo",
      quality: "exact",
    },
    native_pressure: { value: null, status: "unsupported", reason: "demo" },
    paging: { value: { swap_in_pages: 0, swap_out_pages: 0, major_faults: 0 }, status: "available" },
    cgroup: null,
    process_count: 212,
  };
}

const PRESSURE: T.PressureAssessment = {
  level: "normal",
  raw_level: "normal",
  signals: [
    { id: "available_ratio", value: 55, unit: "%", level: "normal", detail: "55% of memory available (demo)" },
    { id: "psi_some_avg10", value: 0.4, unit: "%", level: "normal", detail: "tasks stalled 0.4% of the time (demo)" },
  ],
  missing: [],
  explanation: "Normal: all evaluated signals are within normal ranges. (demo)",
  capped_single_signal: false,
};

export function createDemoBackend(): Backend {
  const st: DemoState = {
    start: Date.now() - 20 * 60_000,
    seq: 0,
    paused: false,
    config: defaultConfig(),
    captures: [],
    active: null,
    watched: null,
  };
  const sampler = (): T.SamplerStatus => ({
    interval_ms: st.config.sampling.interval_secs * 1000,
    paused: st.paused,
    visible: true,
    produced: st.seq,
    dropped: 0,
    gaps: 0,
    last_collect_micros: 1800,
    last_sample_at: new Date().toISOString(),
  });
  const historyStatus = (): T.HistoryStatus => ({
    enabled: st.config.history.enabled,
    writing: st.config.history.enabled,
    written: st.seq,
    lost: 0,
    degraded: false,
    error: null,
  });
  const detail = (id: T.ProcessIdentity): T.ProcessDetail => {
    const now = Date.now();
    const p = processesAt(now, st.start).find((x) => x.identity.pid === id.pid) ?? null;
    const series: [number, number][] = [];
    for (let t = now - 10 * 60_000; t <= now; t += 10_000) {
      const q = processesAt(t, st.start).find((x) => x.identity.pid === id.pid);
      if (q?.rss_bytes) series.push([t, q.rss_bytes]);
    }
    return { sample: p, error: p ? null : "process not found (demo)", metric: "anon", series, growth: null };
  };
  const gaming = (workload: string[]): T.GamingStatus => ({
    background: processesAt(Date.now(), st.start)
      .filter((p) => !workload.includes(p.name))
      .slice(0, 6)
      .map((p) => ({
        pid: p.identity.pid,
        start_time_ms: p.identity.start_time_ms,
        name: p.name,
        rss_bytes: p.rss_bytes,
        cpu_percent: p.cpu_percent,
      })),
    workload_running: [],
    active: st.active,
    captures: st.captures,
    comparison: null,
    notes: ["Demo data: nothing here describes your computer."],
  });
  const devStatus = (): T.DeveloperStatus => ({
    watched: st.watched ? detail(st.watched) : null,
    watched_identity: st.watched,
    running: null,
    last_report: null,
  });
  const exportResult = (): T.ExportResult => ({ paths: [], warning: "Exports are disabled in the demo." });
  const resolve = <R>(v: R) => Promise.resolve(v);

  return {
    kind: "demo",
    appInfo: () =>
      resolve({
        anyram_version: "demo",
        schema_version: "1.0",
        platform: {
          os: "other",
          os_version: "Demo",
          kernel_version: null,
          arch: "demo",
          logical_cpus: 8,
          page_size: 4096,
          adapter: "demo",
        },
        capabilities: [
          { name: "total_bytes", status: "available", source: "demo" },
          { name: "compressed_bytes", status: "unsupported", reason: "demo" },
        ],
        config_path: null,
        config_error: null,
        database_path: null,
        self_pid: 1,
      }),
    overview: (windowSecs, top) => {
      const now = Date.now();
      const step = Math.max(2000, (windowSecs * 1000) / 300);
      const history: T.SystemPoint[] = [];
      for (let t = now - windowSecs * 1000; t <= now; t += step) {
        const used = usedAt(t);
        history.push({
          t: new Date(t).toISOString(),
          total: TOTAL,
          available: TOTAL - used,
          used_estimate: used,
          cache: 3.1 * GIB,
          swap_used: 220 * MIB,
          gap_before: false,
        });
      }
      return resolve({
        snapshot: snapshotAt(now),
        pressure: PRESSURE,
        prediction: { status: "unavailable", reason: "demo data" },
        history,
        window_secs: windowSecs,
        top_processes: processesAt(now, st.start).slice(0, top),
        self_usage: { pid: 1, rss_bytes: 38 * MIB, cpu_percent: 0.3 },
        sampler: sampler(),
        history_status: historyStatus(),
      });
    },
    processes: () => {
      const now = Date.now();
      return resolve({ timestamp: new Date(now).toISOString(), processes: processesAt(now, st.start), note: null });
    },
    inspectProcess: (pid, start_time_ms) => resolve(detail({ pid, start_time_ms })),
    health: () =>
      resolve({
        pressure: PRESSURE,
        prediction: { status: "unavailable", reason: "demo data" },
        growth: [],
        alerts: [],
        observed_secs: (Date.now() - st.start) / 1000,
        min_duration_secs: 600,
      }),
    recommendations: () =>
      resolve({
        generated_at: new Date().toISOString(),
        pressure_level: "normal",
        recommendations: [
          {
            id: "pressure.normal",
            severity: "info",
            title: "No action needed",
            evidence: ["Demo data"],
            explanation: "Memory pressure is normal. High RAM usage by itself is not a problem.",
            limitations: [],
          },
        ],
        automatic_actions: false,
      }),
    setPaused: (paused) => {
      st.paused = paused;
      return resolve(sampler());
    },
    setVisible: () => resolve(undefined),
    getConfig: () => resolve({ config: st.config, path: null, error: null }),
    saveConfig: (config) => {
      st.config = config;
      return resolve({ config, path: null, error: null });
    },
    acknowledgePrivacy: () => {
      st.config = { ...st.config, ui: { ...st.config.ui, privacy_notice_acknowledged: true } };
      return resolve({ config: st.config, path: null, error: null });
    },
    historyStats: () =>
      resolve({ stats: null, status: historyStatus(), retention_days: 7, quota_mib: 100 }),
    historyDelete: () =>
      resolve({ stats: null, status: historyStatus(), retention_days: 7, quota_mib: 100 }),
    historyExport: () => resolve(exportResult()),
    historyTrend: (hours) => resolve({ hours, points: [], source: "demo" }),
    exportReport: () => resolve(exportResult()),
    developerStatus: () => resolve(devStatus()),
    watchProcess: (pid, start_time_ms) => {
      st.watched = pid === null ? null : { pid, start_time_ms };
      return resolve(devStatus());
    },
    startBenchmark: () => Promise.reject({ code: "unavailable", message: "Benchmarks are disabled in the demo." }),
    stopBenchmark: () => resolve(devStatus()),
    exportBenchmark: () => resolve(exportResult()),
    compareReports: () => Promise.reject({ code: "unavailable", message: "Comparison is disabled in the demo." }),
    gamingStatus: (workload) => resolve(gaming(workload)),
    startCapture: (req) => {
      st.active = { label: req.label, workload: req.workload, started: new Date().toISOString() };
      return resolve(gaming(req.workload));
    },
    stopCapture: () => {
      st.active = null;
      return resolve(gaming([]));
    },
    exportCapture: () => resolve(exportResult()),
    onTick(cb) {
      const id = window.setInterval(() => {
        if (st.paused) return;
        st.seq += 1;
        cb({ seq: st.seq, t: new Date().toISOString(), gap_before: false, level: "normal", alert: null });
      }, st.config.sampling.interval_secs * 1000);
      return () => window.clearInterval(id);
    },
  };
}
