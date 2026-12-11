import { useState } from "react";
import { Notice, Panel, StateView } from "../components/ui";
import { useApp } from "../context";
import { useI18n } from "../i18n";
import { errorMessage } from "../ipc/api";
import type { ExportResult } from "../ipc/types";
import { formatBytes, formatDateTime, formatDuration, formatPercent, formatTime } from "../lib/format";
import { useLoader } from "../lib/hooks";
import { ComparisonTable } from "./Developer";

export function parseWorkload(text: string): string[] {
  return [...new Set(text.split(",").map((s) => s.trim()).filter(Boolean))].slice(0, 8);
}

export function Gaming() {
  const { backend, seq } = useApp();
  const { t, locale } = useI18n();
  const [workloadText, setWorkloadText] = useState("");
  const [label, setLabel] = useState("before");
  const [nonce, setNonce] = useState(0);
  const [error, setError] = useState<string | null>(null);
  const [exported, setExported] = useState<ExportResult | null>(null);
  const workload = parseWorkload(workloadText);
  const state = useLoader(() => backend.gamingStatus(workload), `${seq}-${nonce}-${workload.join("|")}`);
  const d = state.data;
  if (!d) return state.error ? <StateView kind="error" message={state.error} onRetry={state.reload} /> : <StateView kind="loading" />;

  const act = (p: Promise<unknown>) => {
    setError(null);
    p.then(() => setNonce((n) => n + 1), (e: unknown) => setError(errorMessage(e)));
  };

  return (
    <div className="page-grid">
      <div className="span-2">
        <Notice tone="info">{t("gaming.intro")}</Notice>
        {error && <Notice tone="error">{error}</Notice>}
        {state.error && <Notice tone="warning">{state.error}</Notice>}
      </div>
      <Panel title={t("gaming.workload")}>
        <div className="form-grid">
          <label>
            {t("gaming.workload")}
            <input className="input" placeholder={t("gaming.workloadHint")} value={workloadText} onChange={(e) => setWorkloadText(e.target.value)} maxLength={300} />
          </label>
          <p className="small">
            {d.workload_running.length > 0 ? t("gaming.running", { names: d.workload_running.join(", ") }) : t("gaming.notRunning")}
          </p>
          <label>
            {t("gaming.label")}
            <input className="input" value={label} onChange={(e) => setLabel(e.target.value)} maxLength={64} />
          </label>
          {d.active ? (
            <>
              <p aria-live="polite">{t("gaming.capturing", { label: d.active.label, time: formatTime(d.active.started, locale) })}</p>
              <button type="button" className="btn btn-primary" onClick={() => act(backend.stopCapture())}>
                {t("gaming.stop")}
              </button>
            </>
          ) : (
            <button type="button" className="btn btn-primary" disabled={!label.trim()} onClick={() => act(backend.startCapture({ label, workload }))}>
              {t("gaming.start")}
            </button>
          )}
        </div>
      </Panel>

      <Panel title={t("gaming.background")}>
        <p className="muted small">{t("gaming.backgroundHint")}</p>
        {d.background.length === 0 ? (
          <StateView kind="empty" />
        ) : (
          <table className="table">
            <thead>
              <tr>
                <th scope="col">{t("processes.col.name")}</th>
                <th scope="col">{t("processes.col.pid")}</th>
                <th scope="col">{t("processes.col.memory")}</th>
                <th scope="col">{t("processes.col.cpu")}</th>
              </tr>
            </thead>
            <tbody>
              {d.background.map((p) => (
                <tr key={`${p.pid}-${p.start_time_ms}`}>
                  <td>{p.name}</td>
                  <td className="num">{p.pid}</td>
                  <td className="num">{formatBytes(p.rss_bytes)}</td>
                  <td className="num">{formatPercent(p.cpu_percent)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
        <ul className="plain small muted">
          {d.notes.map((n) => (
            <li key={n}>{n}</li>
          ))}
        </ul>
      </Panel>

      <Panel title={t("gaming.captures")} className="span-2">
        {d.captures.length === 0 ? (
          <p className="muted">{t("state.empty")}</p>
        ) : (
          <table className="table">
            <thead>
              <tr>
                <th scope="col">{t("gaming.label")}</th>
                <th scope="col">{t("processes.startTime")}</th>
                <th scope="col">{t("health.duration")}</th>
                <th scope="col">{t("metric.available")} (min)</th>
                <th scope="col" />
              </tr>
            </thead>
            <tbody>
              {d.captures.map((c, i) => (
                <tr key={`${c.label}-${c.captured_at}`}>
                  <td>{c.label}</td>
                  <td>{formatDateTime(c.captured_at, locale)}</td>
                  <td>{formatDuration(c.observation_secs)}</td>
                  <td className="num">{formatBytes(c.system.available_min_bytes)}</td>
                  <td>
                    <button
                      type="button"
                      className="btn btn-small"
                      disabled={backend.kind === "demo"}
                      onClick={() => backend.exportCapture(i).then(setExported, (e: unknown) => setError(errorMessage(e)))}
                    >
                      {t("common.export")}
                    </button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
        {exported && exported.paths.length > 0 && (
          <Notice tone="success">
            {t("settings.exported", { paths: exported.paths.join(", ") })} {exported.warning}
          </Notice>
        )}
        {d.comparison && (
          <>
            <h3 className="h3">{t("gaming.compareLast")}</h3>
            <ComparisonTable c={d.comparison} />
          </>
        )}
      </Panel>
    </div>
  );
}
