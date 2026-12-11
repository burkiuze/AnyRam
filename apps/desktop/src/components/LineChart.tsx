import { useEffect, useId, useMemo, useRef, useState, type PointerEvent } from "react";

export interface ChartPoint {
  /** Epoch milliseconds. */
  t: number;
  v: number | null;
  /** Start a new segment here (sampling gap). */
  gap?: boolean;
}

export interface ChartSeries {
  id: string;
  label: string;
  points: ChartPoint[];
  /** CSS color token, e.g. "var(--series-1)". */
  color: string;
  area?: boolean;
  dashed?: boolean;
}

interface Props {
  series: ChartSeries[];
  title: string;
  description: string;
  formatY: (v: number) => string;
  formatX: (t: number) => string;
  /** Fixed y maximum (e.g. total memory); defaults to the data maximum. */
  yMax?: number | null;
  height?: number;
  /** Optional horizontal reference line (e.g. a limit). */
  reference?: { value: number; label: string } | null;
}

const PAD = { top: 12, right: 12, bottom: 22, left: 64 };
const DEFAULT_WIDTH = 640;

function niceMax(v: number): number {
  if (v <= 0) return 1;
  const exp = Math.pow(1024, Math.floor(Math.log(v) / Math.log(1024)));
  const steps = [1, 2, 4, 8, 16, 32, 64, 128, 256, 512, 1024];
  for (const s of steps) if (s * exp >= v) return s * exp;
  return v;
}

/** Split into drawable segments at nulls and gap markers. */
function segments(points: ChartPoint[]): ChartPoint[][] {
  const out: ChartPoint[][] = [];
  let cur: ChartPoint[] = [];
  for (const p of points) {
    if (p.v === null || (p.gap && cur.length > 0)) {
      if (cur.length) out.push(cur);
      cur = [];
    }
    if (p.v !== null) cur.push(p);
  }
  if (cur.length) out.push(cur);
  return out;
}

/** Accessible SVG line/area chart with crosshair tooltip. Points must be
 *  pre-downsampled (the backend sends at most a few hundred). */
export function LineChart({ series, title, description, formatY, formatX, yMax, height = 200, reference }: Props) {
  const id = useId();
  const svgRef = useRef<SVGSVGElement>(null);
  const figRef = useRef<HTMLElement>(null);
  const [hover, setHover] = useState<number | null>(null);
  // Draw in real pixels so text keeps its size in narrow containers.
  const [WIDTH, setWidth] = useState(DEFAULT_WIDTH);
  useEffect(() => {
    const el = figRef.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver((entries) => {
      const w = Math.round(entries[0]?.contentRect.width ?? 0);
      if (w > 120) setWidth(w);
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  const all = series.flatMap((s) => s.points);
  const ts = all.map((p) => p.t);
  const t0 = ts.length ? Math.min(...ts) : 0;
  const t1 = ts.length ? Math.max(...ts) : 1;
  const dataMax = Math.max(0, ...all.map((p) => p.v ?? 0), reference?.value ?? 0);
  const top = yMax && yMax > 0 ? yMax : niceMax(dataMax * 1.1);
  const innerW = WIDTH - PAD.left - PAD.right;
  const innerH = height - PAD.top - PAD.bottom;
  const x = (t: number) => PAD.left + (t1 === t0 ? innerW : ((t - t0) / (t1 - t0)) * innerW);
  const y = (v: number) => PAD.top + innerH - (Math.min(v, top) / top) * innerH;

  const paths = useMemo(
    () =>
      series.map((s) =>
        segments(s.points).map((seg) => {
          const line = seg.map((p, i) => `${i ? "L" : "M"}${x(p.t).toFixed(1)},${y(p.v ?? 0).toFixed(1)}`).join("");
          const first = seg[0];
          const last = seg[seg.length - 1];
          const area =
            first && last
              ? `${line}L${x(last.t).toFixed(1)},${y(0)}L${x(first.t).toFixed(1)},${y(0)}Z`
              : "";
          return { line, area };
        }),
      ),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [series, t0, t1, top, height, WIDTH],
  );

  const ticks = [0, 0.25, 0.5, 0.75, 1].map((f) => f * top);
  const base = series[0]?.points ?? [];

  function onMove(e: PointerEvent<SVGSVGElement>) {
    const svg = svgRef.current;
    if (!svg || base.length === 0) return;
    const rect = svg.getBoundingClientRect();
    const px = ((e.clientX - rect.left) / rect.width) * WIDTH;
    let best = 0;
    let bestD = Infinity;
    base.forEach((p, i) => {
      const d = Math.abs(x(p.t) - px);
      if (d < bestD) {
        bestD = d;
        best = i;
      }
    });
    setHover(best);
  }

  const hp = hover !== null ? base[hover] : undefined;
  const tableRows = base.filter((_, i) => i % Math.max(1, Math.ceil(base.length / 12)) === 0);

  return (
    <figure className="chart" ref={figRef}>
      <svg
        ref={svgRef}
        viewBox={`0 0 ${WIDTH} ${height}`}
        role="img"
        aria-labelledby={`${id}-t ${id}-d`}
        onPointerMove={onMove}
        onPointerLeave={() => setHover(null)}
      >
        <title id={`${id}-t`}>{title}</title>
        <desc id={`${id}-d`}>{description}</desc>
        {ticks.map((v) => (
          <g key={v} className="chart-grid">
            <line x1={PAD.left} x2={WIDTH - PAD.right} y1={y(v)} y2={y(v)} />
            <text x={PAD.left - 8} y={y(v) + 4} textAnchor="end">
              {formatY(v)}
            </text>
          </g>
        ))}
        {ts.length > 0 && (
          <g className="chart-axis">
            <text x={PAD.left} y={height - 6}>
              {formatX(t0)}
            </text>
            <text x={WIDTH - PAD.right} y={height - 6} textAnchor="end">
              {formatX(t1)}
            </text>
          </g>
        )}
        {reference && reference.value <= top && (
          <g className="chart-reference">
            <line x1={PAD.left} x2={WIDTH - PAD.right} y1={y(reference.value)} y2={y(reference.value)} />
            <text x={WIDTH - PAD.right - 4} y={y(reference.value) - 4} textAnchor="end">
              {reference.label}
            </text>
          </g>
        )}
        {series.map((s, si) =>
          paths[si]?.map((p, pi) => (
            <g key={`${s.id}-${pi}`}>
              {s.area && <path d={p.area} fill={s.color} className="chart-area" />}
              <path
                d={p.line}
                stroke={s.color}
                className="chart-line"
                strokeDasharray={s.dashed ? "5 4" : undefined}
              />
            </g>
          )),
        )}
        {hp && (
          <g className="chart-hover">
            <line x1={x(hp.t)} x2={x(hp.t)} y1={PAD.top} y2={PAD.top + innerH} />
            {series.map((s) => {
              const q = s.points[hover ?? 0];
              return q && q.v !== null ? (
                <circle key={s.id} cx={x(q.t)} cy={y(q.v)} r={4} fill={s.color} className="chart-dot" />
              ) : null;
            })}
          </g>
        )}
      </svg>
      {hp && (
        <div
          className="chart-tooltip"
          style={{ left: `${(x(hp.t) / WIDTH) * 100}%` }}
          role="status"
          aria-live="off"
        >
          <div className="chart-tooltip-time">{formatX(hp.t)}</div>
          {series.map((s) => {
            const q = s.points[hover ?? 0];
            return (
              <div key={s.id} className="chart-tooltip-row">
                <span className="swatch" style={{ background: s.color }} aria-hidden="true" />
                <span>{s.label}</span>
                <strong>{q && q.v !== null ? formatY(q.v) : "—"}</strong>
              </div>
            );
          })}
        </div>
      )}
      {series.length > 1 && (
        <figcaption className="chart-legend">
          {series.map((s) => (
            <span key={s.id} className="chart-legend-item">
              <span className={`swatch${s.dashed ? " dashed" : ""}`} style={{ borderColor: s.color, background: s.dashed ? "transparent" : s.color }} aria-hidden="true" />
              {s.label}
            </span>
          ))}
        </figcaption>
      )}
      <table className="visually-hidden">
        <caption>{title}</caption>
        <thead>
          <tr>
            <th scope="col">time</th>
            {series.map((s) => (
              <th key={s.id} scope="col">
                {s.label}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {tableRows.map((p) => (
            <tr key={p.t}>
              <td>{formatX(p.t)}</td>
              {series.map((s) => {
                const q = s.points.find((z) => z.t === p.t);
                return <td key={s.id}>{q && q.v !== null ? formatY(q.v) : "—"}</td>;
              })}
            </tr>
          ))}
        </tbody>
      </table>
    </figure>
  );
}
