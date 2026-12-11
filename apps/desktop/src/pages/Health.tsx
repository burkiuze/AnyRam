import { useState } from "react";
import { LevelBadge, Notice, Panel, StateView } from "../components/ui";
import { useApp } from "../context";
import { useI18n, type MessageKey } from "../i18n";
import type { LeakFinding } from "../ipc/types";
import { formatBytes, formatDateTime, formatDuration, formatRate } from "../lib/format";
import { useLoader } from "../lib/hooks";

export function Health() {
  const { backend, seq } = useApp();
  const { t, locale } = useI18n();
  const state = useLoader(() => backend.health(), seq);
  const [showAll, setShowAll] = useState(false);
  const d = state.data;
  if (!d) return state.error ? <StateView kind="error" message={state.error} onRetry={state.reload} /> : <StateView kind="loading" />;

  const suspected = d.growth.filter((g) => g.verdict === "suspected_sustained_growth");
  return (
    <div className="page-grid">
      {state.error && <Notice tone="warning">{state.error}</Notice>}
      <Panel title={t("health.signals")} actions={<LevelBadge level={d.pressure?.level ?? null} large />}>
        {!d.pressure ? (
          <StateView kind="loading" message={t("status.waiting")} />
        ) : (
          <>
            <p>{d.pressure.explanation}</p>
            {d.pressure.capped_single_signal && <Notice tone="info">{t("health.capped")}</Notice>}
            <ul className="signals">
              {d.pressure.signals.map((s) => (
                <li key={s.id}>
                  <LevelBadge level={s.level} />
                  <span>{s.detail}</span>
                </li>
              ))}
            </ul>
            {d.pressure.missing.length > 0 && (
              <>
                <h3 className="h3">{t("health.missing")}</h3>
                <ul className="plain muted small">
                  {d.pressure.missing.map((m) => (
                    <li key={m}>{m}</li>
                  ))}
                </ul>
              </>
            )}
          </>
        )}
      </Panel>

      <Panel title={t("health.alerts")}>
        {d.alerts.length === 0 ? (
          <p className="muted">{t("health.noAlerts")}</p>
        ) : (
          <ol className="alerts">
            {[...d.alerts].reverse().map((a) => (
              <li key={`${a.t}-${a.to}`}>
                <time className="muted small">{formatDateTime(a.t, locale)}</time>
                <span>
                  <LevelBadge level={a.from} /> → <LevelBadge level={a.to} />
                </span>
                <span className="small">{a.explanation}</span>
              </li>
            ))}
          </ol>
        )}
      </Panel>

      <Panel className="span-2" title={t("health.growth")}>
        <p className="muted">{t("health.growthIntro", { mins: Math.round(d.min_duration_secs / 60) })}</p>
        <p className="small">
          {t("health.observed", { time: formatDuration(d.observed_secs) })} · {t("health.tracked", { n: d.growth.length })}
        </p>
        {suspected.length === 0 ? (
          <Notice tone="success">{t("health.noGrowth")}</Notice>
        ) : (
          suspected.map((g) => <GrowthCard key={`${g.identity.pid}-${g.identity.start_time_ms}`} g={g} />)
        )}
        <label className="check">
          <input type="checkbox" checked={showAll} onChange={(e) => setShowAll(e.target.checked)} />
          {t("health.showAll")}
        </label>
        {showAll && (
          <table className="table">
            <thead>
              <tr>
                <th scope="col">{t("processes.col.name")}</th>
                <th scope="col">{t("processes.col.pid")}</th>
                <th scope="col">{t("health.rate")}</th>
                <th scope="col">{t("health.status")}</th>
              </tr>
            </thead>
            <tbody>
              {d.growth.map((g) => (
                <tr key={`${g.identity.pid}-${g.identity.start_time_ms}`}>
                  <td>{g.name}</td>
                  <td className="num">{g.identity.pid}</td>
                  <td className="num">{formatRate(g.rate_bytes_per_sec)}</td>
                  <td className="small">{g.label}{"reason" in g ? ` — ${g.reason}` : ""}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </Panel>
    </div>
  );
}

function GrowthCard({ g }: { g: LeakFinding }) {
  const { t } = useI18n();
  return (
    <article className="finding">
      <header>
        <strong>{g.name}</strong> <span className="muted">PID {g.identity.pid}</span>
        <span className="tag tag-warning">
          <span aria-hidden="true">▲</span> {g.label}
        </span>
        {g.confidence && <span className="tag">{t("health.confidence", { level: t(`confidence.${g.confidence}` as MessageKey) })}</span>}
      </header>
      <dl className="facts inline">
        <dt>{t("health.rate")}</dt>
        <dd>{formatRate(g.rate_bytes_per_sec)}</dd>
        <dt>{t("health.growthTotal")}</dt>
        <dd>
          {formatBytes(g.start_bytes)} → {formatBytes(g.end_bytes)}
        </dd>
        <dt>{t("health.duration")}</dt>
        <dd>{formatDuration(g.duration_secs)}</dd>
      </dl>
      <details>
        <summary>{t("health.evidence")}</summary>
        <ul className="plain small">
          {g.evidence.map((e) => (
            <li key={e}>{e}</li>
          ))}
        </ul>
        <h4 className="h4">{t("health.limitations")}</h4>
        <ul className="plain small muted">
          {g.limitations.map((e) => (
            <li key={e}>{e}</li>
          ))}
        </ul>
      </details>
    </article>
  );
}
