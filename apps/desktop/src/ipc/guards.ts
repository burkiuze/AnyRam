// Minimal runtime validation of IPC payloads. The backend is trusted code,
// but a version mismatch must surface as a clear error, not a blank page.

export class PayloadError extends Error {
  constructor(what: string, detail: string) {
    super(`unexpected ${what} payload from the backend: ${detail}`);
    this.name = "PayloadError";
  }
}

function isObject(v: unknown): v is Record<string, unknown> {
  return typeof v === "object" && v !== null && !Array.isArray(v);
}

/** Check that `v` is an object with the given keys and key types
 *  ("array", "object", "string", "number", "boolean", "nullable-object",
 *  "nullable-string", "nullable-number", "any"). */
export function expectShape<T>(what: string, v: unknown, shape: Record<string, string>): T {
  if (!isObject(v)) throw new PayloadError(what, "not an object");
  for (const [key, kind] of Object.entries(shape)) {
    if (!(key in v)) throw new PayloadError(what, `missing "${key}"`);
    const x = v[key];
    const nullable = kind.startsWith("nullable-");
    const base = nullable ? kind.slice("nullable-".length) : kind;
    if (nullable && x === null) continue;
    const ok =
      base === "any" ||
      (base === "array" && Array.isArray(x)) ||
      (base === "object" && isObject(x)) ||
      (base !== "array" && base !== "object" && typeof x === base);
    if (!ok) throw new PayloadError(what, `"${key}" should be ${kind}`);
  }
  return v as T;
}

export const SHAPES = {
  app_info: { anyram_version: "string", platform: "object", capabilities: "array", self_pid: "number" },
  overview: {
    snapshot: "nullable-object",
    pressure: "nullable-object",
    prediction: "object",
    history: "array",
    top_processes: "array",
    sampler: "object",
    history_status: "object",
  },
  processes: { timestamp: "nullable-string", processes: "array" },
  inspect_process: { sample: "nullable-object", series: "array", growth: "nullable-object" },
  health: { pressure: "nullable-object", prediction: "object", growth: "array", alerts: "array" },
  recommendations: { recommendations: "array", automatic_actions: "boolean" },
  config: { config: "object" },
  history_stats: { stats: "nullable-object", status: "object", retention_days: "number" },
  trend: { hours: "number", points: "array" },
  export: { paths: "array", warning: "string" },
  developer_status: { watched: "nullable-object", running: "nullable-object", last_report: "nullable-object" },
  bench_progress: { target: "object", samples: "array", elapsed_secs: "number" },
  comparison: { kind: "string", rows: "array" },
  gaming_status: { background: "array", captures: "array", active: "nullable-object", notes: "array" },
  sampler: { interval_ms: "number", paused: "boolean" },
  tick: { seq: "number", t: "string", gap_before: "boolean" },
} satisfies Record<string, Record<string, string>>;

export type ShapeName = keyof typeof SHAPES;
