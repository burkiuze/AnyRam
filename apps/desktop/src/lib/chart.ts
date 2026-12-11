import type { ChartPoint } from "../components/LineChart";
import type { SystemPoint } from "../ipc/types";

export function systemSeries(points: SystemPoint[], pick: (p: SystemPoint) => number | null): ChartPoint[] {
  return points.map((p) => ({ t: new Date(p.t).getTime(), v: pick(p), gap: p.gap_before }));
}

export function pairSeries(points: [number, number][]): ChartPoint[] {
  return points.map(([t, v]) => ({ t, v }));
}
