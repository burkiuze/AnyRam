import { useState, type FormEvent } from "react";
import { LineChart } from "../components/LineChart";
import { Notice, Panel, StateView } from "../components/ui";
import { useApp } from "../context";
import { useI18n, type MessageKey } from "../i18n";
import { errorMessage } from "../ipc/api";
import type { BenchmarkReport, ComparisonPayload, Distribution, ExportResult } from "../ipc/types";
import { pairSeries } from "../lib/chart";
import { formatBytes, formatDuration, formatRate, formatTime, formatBytesTick } from "../lib/format";
import { useLoader } from "../lib/hooks";
import { ProcessFacts } from "./Processes";

export function Developer() {
  const { backend, seq } = useApp();
  const { t, locale } = useI18n();
  const [nonce, setNonce] = useState(0);
  const state = useLoader(() => backend.developerStatus(), `${seq}-${nonce}`);
  const [pidText, setPidText] = useState("");
  const [duration, setDuration] = useState(60);
  const [intervalMs, setIntervalMs] = useState(1000);
  const [error, setError] = useState<string | null>(null);
  const [exported, setExported] = useState<ExportResult | null>(null);
  const refresh = () => setNonce((n) => n + 1);
  const run = (p: Promise<unknown>) => {
    setError(null);
    p.then(refresh, (e: unknown) => setError(errorMessage(e)));
  };

  const d = state.data;
  if (!d) return state.error ? <StateView kind="error" message={state.error} onRetry={state.reload} /> : <StateView kind="loading" />;
  const watched = d.watched;
  const id = d.watched_identity;

  async function watchPid(e: FormEvent) {
    e.preventDefault();
    const pid = Number.parseInt(pidText, 10);
    if (!Number.isInteger(pid) || pid <= 0) {
      setError(t("state.error"));
      return;
    }
    // Resolve the PID to a full identity (PID + start time) first.
    const list = await backend.processes();
    const p = list.processes.find((x) => x.identity.pid === pid);
    if (!p) {
      setError(t("processes.exited"));
      return;
    }
    run(backend.watchProcess(p.identity.pid, p.identity.start_time_ms));
  }

  return (
    <div className="page-grid">
      {error && (
        <div className="span-2">
          <Notice tone="error">{error}</Notice>
        </div>
      )}
      <Panel title={t("dev.watch")} className="span-2">
        <form className="toolbar" onSubmit={(e) => void watchPid(e)}>
          <label className="field-inline">
            {t("dev.pid")}
            <input className="input input-narrow" inputMode="numeric" value={pidText} onChange={(e) => setPidText(e.target.value)} />
          </label>
          <button type="submit" className="btn">
            {t("dev.watchButton")}
          </button>
          {id && (
            <button type="button" className="btn btn-ghost" onClick={() => run(backend.watchProcess(null, null))}>
              {t("dev.unwatch")}
            </button>
          )}
        </form>
        {!id && <p className="muted">{t("dev.watchHint")}</p>}
        {id && watched && (
          <div className="dev-watch">
            {watched.sample ? <ProcessFacts p={watched.sample} /> : <Notice tone="warning">{t("processes.exited")}</Notice>}
            <div>
              {watched.series.length > 1 ? (
                <LineChart
                  title={t("processes.growthChart")}
                  description={watched.metric ?? ""}
                  height={170}
                  formatY={formatBytesTick}
                  formatX={(ms) => formatTime(new Date(ms).toISOString(), locale)}
                  series={[{ id: "m", label: watched.metric ?? "memory", color: "var(--series-1)", area: true, points: pairSeries(watched.series) }]}
                />
              ) : (
                <StateView kind="loading" message={t("status.waiting")} />
              )}
              {watched.growth && (
                <p className="small">
                  <strong>{watched.growth.label}</strong> · {formatRate(watched.growth.rate_bytes_per_sec)}
                  {"reason" in watched.growth ? ` — ${watched.growth.reason}` : ""}
                </p>
              )}
            </div>
          </div>
        )}
      </Panel>

      <Panel title={t("dev.benchmark")}>
        <p className="muted small">{t("dev.noTerminate")}</p>
        {d.running ? (
          <>
            <p aria-live="polite">
              {t("dev.running", {
                name: d.running.name,
                elapsed: formatDuration(d.running.elapsed_secs),
                duration: formatDuration(d.running.duration_secs),
              })}
            </p>
            <progress max={d.running.duration_secs} value={Math.min(d.running.elapsed_secs, d.running.duration_secs)} />
            {d.running.samples.length > 1 && (
              <LineChart
                title={t("dev.benchmark")}
                description={d.running.name}
                height={150}
                formatY={formatBytesTick}
                formatX={(ms) => formatDuration(ms / 1000)}
                series={[
                  {
                    id: "rss",
                    label: "RSS",
                    color: "var(--series-1)",
                    points: d.running.samples.map((s) => ({ t: s.t_ms, v: s.rss_bytes })),
                  },
                ]}
              />
            )}
            <button type="button" className="btn" onClick={() => run(backend.stopBenchmark())}>
              {t("dev.stop")}
            </button>
          </>
        ) : (
          <form
            className="form-grid"
            onSubmit={(e) => {
              e.preventDefault();
              if (!id) return;
              run(backend.startBenchmark({ pid: id.pid, start_time_ms: id.start_time_ms, duration_secs: duration, interval_ms: intervalMs }));
            }}
          >
            <label>
              {t("dev.duration")}
              <input className="input" type="number" min={5} max={14400} value={duration} onChange={(e) => setDuration(Number(e.target.value))} />
            </label>
            <label>
              {t("dev.interval")}
              <input className="input" type="number" min={250} max={60000} step={250} value={intervalMs} onChange={(e) => setIntervalMs(Number(e.target.value))} />
            </label>
            <button type="submit" className="btn btn-primary" disabled={!id}>
              {t("dev.start")}
            </button>
            {!id && <p className="muted small">{t("dev.watchHint")}</p>}
          </form>
        )}
        <p className="muted small">{t("dev.cliHint")}</p>
      </Panel>

      <Panel title={t("dev.lastReport")}>
        {d.last_report ? (
          <ReportSummary
            r={d.last_report}
            onExport={(format) => {
              setError(null);
              backend.exportBenchmark(format).then(setExported, (e: unknown) => setError(errorMessage(e)));
            }}
          />
        ) : (
          <p className="muted">{t("state.empty")}</p>
        )}
        {exported && exported.paths.length > 0 && (
          <Notice tone="success">
            {t("settings.exported", { paths: exported.paths.join(", ") })} {exported.warning}
          </Notice>
        )}
      </Panel>

      <Panel title={t("dev.compare")} className="span-2">
        <CompareFiles />
      </Panel>
    </div>
  );
}

function DistRow({ label, d }: { label: string; d: Distribution | null }) {
  const { t } = useI18n();
  if (!d) return null;
  return (
    <tr>
      <th scope="row">{label}</th>
      <td className="num">{formatBytes(d.median)}</td>
      <td className="num">{formatBytes(d.p95)}</td>
      <td className="num">{formatBytes(d.peak)}</td>
      <td className="num" title={t("dev.samples")}>
        {d.samples}
      </td>
    </tr>
  );
}

function ReportSummary({ r, onExport }: { r: BenchmarkReport; onExport: (f: "json" | "csv") => void }) {
  const { t } = useI18n();
  const s = r.summary;
  return (
    <div>
      <p>
        <strong>{r.target.name}</strong> <span className="muted">PID {r.target.pid}</span> · {formatDuration(s.duration_secs)} ·{" "}
        {t("dev.endReason")}: {t(`end.${r.end_reason}` as MessageKey)}
      </p>
      <table className="table">
        <thead>
          <tr>
            <th />
            <th scope="col">{t("dev.median")}</th>
            <th scope="col">{t("dev.p95")}</th>
            <th scope="col">{t("dev.peak")}</th>
            <th scope="col">n</th>
          </tr>
        </thead>
        <tbody>
          <DistRow label="RSS" d={s.rss} />
          <DistRow label={s.metric ?? "growth"} d={s.growth_metric} />
          <DistRow label="PSS" d={s.pss} />
        </tbody>
      </table>
      <p className="small">
        {t("health.rate")}: {formatRate(s.growth_rate_bytes_per_sec)}
      </p>
      <ul className="plain small muted">
        {r.notes.map((n) => (
          <li key={n}>{n}</li>
        ))}
      </ul>
      <div className="toolbar">
        <button type="button" className="btn" onClick={() => onExport("json")}>
          {t("dev.exportJson")}
        </button>
        <button type="button" className="btn" onClick={() => onExport("csv")}>
          {t("dev.exportCsv")}
        </button>
      </div>
    </div>
  );
}

export function ComparisonTable({ c }: { c: ComparisonPayload }) {
  const fmt = (v: number | null, unit: string) => {
    if (v === null) return "—";
    if (unit === "bytes") return formatBytes(v);
    if (unit === "bytes/s") return formatRate(v);
    if (unit === "percent") return `${v.toFixed(1)}%`;
    if (unit === "seconds") return formatDuration(v);
    if (unit === "count") return String(Math.round(v));
    return `${v.toFixed(1)} ${unit}`;
  };
  const [a, b] = c.kind === "benchmark_comparison" ? [c.a_label, c.b_label] : [c.before, c.after];
  const warnings = c.kind === "benchmark_comparison" ? c.warnings : c.caveats;
  return (
    <>
      <table className="table">
        <thead>
          <tr>
            <th scope="col" />
            <th scope="col">{a}</th>
            <th scope="col">{b}</th>
            <th scope="col">Δ</th>
          </tr>
        </thead>
        <tbody>
          {c.rows.map((r) => (
            <tr key={r.metric}>
              <th scope="row">{r.metric}</th>
              <td className="num">{fmt(r.a, r.unit)}</td>
              <td className="num">{fmt(r.b, r.unit)}</td>
              <td className="num">
                {fmt(r.delta, r.unit)}
                {r.delta_percent !== null ? ` (${r.delta_percent > 0 ? "+" : ""}${r.delta_percent.toFixed(1)}%)` : ""}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
      {warnings.length > 0 && (
        <ul className="plain small muted">
          {warnings.map((w) => (
            <li key={w}>
              <span aria-hidden="true">▲ </span>
              {w}
            </li>
          ))}
        </ul>
      )}
    </>
  );
}

function CompareFiles() {
  const { backend } = useApp();
  const { t } = useI18n();
  const [files, setFiles] = useState<[File | null, File | null]>([null, null]);
  const [result, setResult] = useState<ComparisonPayload | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [a, b] = files;
  return (
    <div>
      <p className="muted small">{t("dev.compareHint")}</p>
      <div className="toolbar">
        <label className="field-inline">
          {t("dev.fileA")}
          <input type="file" accept=".json,application/json" onChange={(e) => setFiles([e.target.files?.[0] ?? null, b])} />
        </label>
        <label className="field-inline">
          {t("dev.fileB")}
          <input type="file" accept=".json,application/json" onChange={(e) => setFiles([a, e.target.files?.[0] ?? null])} />
        </label>
        <button
          type="button"
          className="btn"
          disabled={!a || !b}
          onClick={() => {
            if (!a || !b) return;
            setError(null);
            Promise.all([a.text(), b.text()])
              .then(([ta, tb]) => backend.compareReports(ta, tb, a.name, b.name))
              .then(setResult, (e: unknown) => setError(errorMessage(e)));
          }}
        >
          {t("dev.compareButton")}
        </button>
      </div>
      {error && <Notice tone="error">{error}</Notice>}
      {result && <ComparisonTable c={result} />}
    </div>
  );
}
