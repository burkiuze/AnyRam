// The fixtures are real backend payloads (anonymised) written by the Rust
// contract test; this side checks them against what the UI expects.
import { describe, expect, it } from "vitest";
import { expectShape, PayloadError, SHAPES, type ShapeName } from "./guards";
import type * as T from "./types";

const fixtures = import.meta.glob<{ default: unknown }>("./__contract__/*.json", { eager: true });
const load = (name: string): unknown => {
  const f = fixtures[`./__contract__/${name}.json`];
  if (!f) throw new Error(`missing fixture ${name}`);
  return f.default;
};

const MAP: [string, ShapeName][] = [
  ["app_info", "app_info"],
  ["overview", "overview"],
  ["processes", "processes"],
  ["inspect_process", "inspect_process"],
  ["health", "health"],
  ["recommendations", "recommendations"],
  ["config", "config"],
  ["history_stats", "history_stats"],
  ["trend", "trend"],
  ["developer_status", "developer_status"],
  ["gaming_status", "gaming_status"],
  ["tick", "tick"],
];

describe("IPC contract", () => {
  it.each(MAP)("%s matches the UI's expected shape", (file, shape) => {
    expect(() => expectShape(file, load(file), SHAPES[shape])).not.toThrow();
  });

  it("overview fields used by the UI are present", () => {
    const o = load("overview") as T.Overview;
    expect(o.snapshot).not.toBeNull();
    const s = o.snapshot as T.SystemSnapshot;
    for (const k of ["total_bytes", "available_bytes", "cache_bytes", "used_estimate_bytes", "swap_used_bytes", "commit_used_bytes"] as const) {
      expect(s[k]).toHaveProperty("status");
      expect(s[k]).toHaveProperty("value");
    }
    expect(["available", "unavailable"]).toContain(o.prediction.status);
    const p = o.top_processes[0] as T.ProcessView;
    expect(p.identity).toHaveProperty("pid");
    expect(p).toHaveProperty("rss_bytes");
    expect(p).toHaveProperty("access");
    expect(o.sampler).toHaveProperty("interval_ms");
  });

  it("config round-trips the fields Settings edits", () => {
    const c = (load("config") as T.ConfigPayload).config;
    expect(typeof c.sampling.interval_secs).toBe("number");
    expect(typeof c.sampling.low_power_interval_secs).toBe("number");
    expect(typeof c.history.enabled).toBe("boolean");
    expect(c.pressure.available_ratio).toHaveLength(3);
    expect(["system", "dark", "light"]).toContain(c.ui.theme);
    expect(["en", "tr"]).toContain(c.ui.language);
  });

  it("recommendations never claim automatic actions", () => {
    const r = load("recommendations") as T.RecommendationsPayload;
    expect(r.automatic_actions).toBe(false);
    for (const rec of r.recommendations) expect(rec.action?.automatic ?? false).toBe(false);
  });

  it("rejects malformed payloads with a clear error", () => {
    expect(() => expectShape("overview", null, SHAPES.overview)).toThrow(PayloadError);
    expect(() => expectShape("overview", { snapshot: null }, SHAPES.overview)).toThrow(/missing "pressure"/);
    expect(() => expectShape("tick", { seq: "1", t: "x", gap_before: false }, SHAPES.tick)).toThrow(/seq/);
  });
});
