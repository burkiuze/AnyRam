import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { Backend } from "./api";
import { expectShape, SHAPES, type ShapeName } from "./guards";
import type * as T from "./types";

const TICK_EVENT = "anyram://tick";

async function call<R>(cmd: string, shape: ShapeName | null, args?: Record<string, unknown>): Promise<R> {
  const result = await invoke<unknown>(cmd, args);
  return shape ? expectShape<R>(cmd, result, SHAPES[shape]) : (result as R);
}

export function isTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export function createTauriBackend(): Backend {
  return {
    kind: "tauri",
    appInfo: () => call("app_info", "app_info"),
    overview: (windowSecs, top) => call("overview", "overview", { windowSecs, top }),
    processes: () => call("processes", "processes"),
    inspectProcess: (pid, startTimeMs) => call("inspect_process", "inspect_process", { pid, startTimeMs }),
    health: () => call("health", "health"),
    recommendations: () => call("recommendations", "recommendations"),
    setPaused: (paused) => call("set_paused", "sampler", { paused }),
    setVisible: (visible) => call("set_visible", null, { visible }),
    getConfig: () => call("get_config", "config"),
    saveConfig: (config: T.Config) => call("save_config", "config", { config }),
    acknowledgePrivacy: () => call("acknowledge_privacy", "config"),
    historyStats: () => call("history_stats", "history_stats"),
    historyDelete: (confirm) => call("history_delete", "history_stats", { confirm }),
    historyExport: (format) => call("history_export", "export", { format }),
    historyTrend: (hours) => call("history_trend", "trend", { hours }),
    exportReport: () => call("export_report", "export"),
    developerStatus: () => call("developer_status", "developer_status"),
    watchProcess: (pid, startTimeMs) => call("watch_process", "developer_status", { pid, startTimeMs }),
    startBenchmark: (request) => call("start_benchmark", "bench_progress", { request }),
    stopBenchmark: () => call("stop_benchmark", "developer_status"),
    exportBenchmark: (format) => call("export_benchmark", "export", { format }),
    compareReports: (a, b, aLabel, bLabel) => call("compare_reports", "comparison", { a, b, aLabel, bLabel }),
    gamingStatus: (workload) => call("gaming_status", "gaming_status", { workload }),
    startCapture: (request) => call("start_capture", "gaming_status", { request }),
    stopCapture: () => call("stop_capture", "gaming_status"),
    exportCapture: (index) => call("export_capture", "export", { index }),
    onTick(cb) {
      let active = true;
      let unlisten: (() => void) | null = null;
      listen<unknown>(TICK_EVENT, (e) => {
        if (!active) return;
        try {
          cb(expectShape<T.TickPayload>("tick", e.payload, SHAPES.tick));
        } catch (err) {
          console.error(err);
        }
      })
        .then((fn) => {
          if (active) unlisten = fn;
          else fn();
        })
        .catch((err: unknown) => console.error("could not listen for ticks", err));
      return () => {
        active = false;
        unlisten?.();
      };
    },
  };
}
