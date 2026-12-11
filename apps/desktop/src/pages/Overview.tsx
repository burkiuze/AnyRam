import { useState } from "react";
import { LineChart } from "../components/LineChart";
import { LevelBadge, MetricText, Notice, Panel, StateView, StatTile, UsageBar } from "../components/ui";
import { useApp } from "../context";
import { useI18n } from "../i18n";
import type { Overview as OverviewData } from "../ipc/types";
import { systemSeries } from "../lib/chart";
import { formatBytes, formatPercent, formatTime, ratio, formatBytesTick } from "../lib/format";
import { useLoader } from "../lib/hooks";

const WINDOWS = [
  { secs: 60, label: "1m" },
  { secs: 300, label: "5m" },
  { secs: 900, label: "15m" },
  { secs: 3600, label: "1h" },
];

export function Overview() {
  const { backend, seq, navigate } = useApp();
  const { t } = useI18n();
  const [windowSecs, setWindowSecs] = useState(300);
  const state = useLoader(() => backend.overview(windowSecs, 8), `${seq}-${windowSecs}`);
  const d = state.data;

  if (!d) {
    return state.error ? <StateView kind="error" message={state.error} onRetry={state.reload} /> : <StateView kind="loading" />;
  }
  if (!d.snapshot) return <StateView kind="loading" message={t("status.waiting")} />;
  return <OverviewBody d={d} windowSecs={windowSecs} setWindowSecs={setWindowSecs} error={state.error} onProcess={(pid) => navigate("processes", pid)} />;
}

export function OverviewBody({
  d,
  windowSecs,
  setWindowSecs,
  error,
  onProcess,
}: {
  d: OverviewData;
  windowSecs: number;
  setWindowSecs: (n: number) => void;
  error: string | null;
  onProcess: (pid: number) => void;
}) {
  const { t, locale } = useI18n();
  const s = d.snapshot;
  if (!s) return null;
  const total = s.total_bytes.value;
  const used = s.used_estimate_bytes.value;
  const cache = s.cache_bytes.value;
  const avail = s.available_bytes.value;
  const usedPct = ratio(used, total);
  const fmt = (v: number) => formatBytes(v);
  const winLabel = WINDOWS.find((w) => w.secs === windowSecs)?.label ?? `${windowSecs}s`;
  const cg = s.cgroup;
  const cgLimit = cg?.limit_bytes != null && total != null && cg.limit_bytes < total ? cg.limit_bytes : null;

  const commitText = () => {
    const cu = s.commit_used_bytes.value;
    if (cu === null) return <MetricText metric={s.commit_used_bytes} format={fmt} />;
    return formatBytes(cu);
  };

  return (
    <div className="page-grid">
      {error && <Notice tone="warning">{error}</Notice>}
      {!d.history_status.enabled && <Notice tone="info">{t("overview.historyOff")}</Notice>}
      {d.history_status.enabled && d.history_status.error && (
        <Notice tone="warning">{t("overview.historyError", { error: d.history_status.error })}</Notice>
      )}
      <Panel className="span-2">
        <div className="stats">
          <StatTile
            label={t("metric.used")}
            note={t("metric.usedNote")}
            value={<MetricText metric={s.used_estimate_bytes} format={fmt} />}
            sub={
              usedPct !== null ? (
                <>
                  {formatPercent(usedPct * 100)} {t("metric.of", { total: formatBytes(total) })}
                </>
              ) : null
            }
          />
          <StatTile label={t("metric.available")} value={<MetricText metric={s.available_bytes} format={fmt} />} />
          <StatTile label={t("metric.cache")} note={t("metric.cacheNote")} value={<MetricText metric={s.cache_bytes} format={fmt} />} />
          <StatTile
            label={t("metric.swap")}
            value={<MetricText metric={s.swap_used_bytes} format={fmt} />}
            sub={s.swap_total_bytes.value !== null ? t("metric.of", { total: formatBytes(s.swap_total_bytes.value) }) : null}
          />
          <StatTile
            label={t("metric.commit")}
            value={commitText()}
            sub={
              <>
                {s.commit_limit_bytes.value !== null && t("metric.of", { total: formatBytes(s.commit_limit_bytes.value) })}
                {s.commit_limit_enforced === false && <> · {t("metric.notEnforced")}</>}
              </>
            }
          />
          <StatTile label={t("metric.pressure")} value={<LevelBadge level={d.pressure?.level ?? null} large />} sub={d.pressure?.capped_single_signal ? t("health.capped") : null} />
        </div>
        {total !== null && used !== null && (
          <>
            <UsageBar
              label={`${t("metric.used")} ${formatBytes(used)}, ${t("metric.cache")} ${formatBytes(cache)}, ${t("metric.available")} ${formatBytes(avail)}`}
              segments={[
                { key: "used", label: t("metric.used"), value: Math.max(0, used), className: "seg-used" },
                { key: "cache", label: t("metric.cache"), value: Math.min(cache ?? 0, Math.max(0, total - used)), className: "seg-cache" },
                { key: "free", label: t("metric.free"), value: Math.max(0, total - used - (cache ?? 0)), className: "seg-free" },
              ]}
            />
            <div className="usage-legend">
              <span><span className="swatch seg-used" aria-hidden="true" /> {t("metric.used")}</span>
              <span><span className="swatch seg-cache" aria-hidden="true" /> {t("metric.cache")}</span>
              <span><span className="swatch seg-free" aria-hidden="true" /> {t("metric.free")}</span>
            </div>
          </>
        )}
        {cg && (
          <p className="muted small">
            {t("overview.cgroup")}: {formatBytes(cg.current_bytes)} / {cg.limit_bytes !== null ? formatBytes(cg.limit_bytes) : "∞"}
          </p>
        )}
      </Panel>

      <Panel
        className="span-2"
        title={t("overview.chart")}
        actions={
          <div className="segmented" role="group" aria-label={t("overview.window")}>
            {WINDOWS.map((w) => (
              <button
                key={w.secs}
                type="button"
                className={w.secs === windowSecs ? "active" : undefined}
                aria-pressed={w.secs === windowSecs}
                onClick={() => setWindowSecs(w.secs)}
              >
                {w.label}
              </button>
            ))}
          </div>
        }
      >
        {d.history.length < 2 ? (
          <StateView kind="loading" message={t("status.waiting")} />
        ) : (
          <LineChart
            title={t("overview.chart")}
            description={t("overview.chartDesc", { window: winLabel })}
            yMax={cgLimit ?? total}
            formatY={formatBytesTick}
            formatX={(ms) => formatTime(new Date(ms).toISOString(), locale)}
            reference={cgLimit !== null ? { value: cgLimit, label: t("overview.cgroup") } : null}
            series={[
              { id: "used", label: t("metric.used"), color: "var(--series-1)", area: true, points: systemSeries(d.history, (p) => p.used_estimate) },
            ]}
          />
        )}
        <p className="muted small">
          <strong>{t("overview.prediction")}:</strong>{" "}
          {d.prediction.status === "available"
            ? d.prediction.projections
                .map((p) =>
                  t("overview.predictionAt", {
                    mins: Math.round(p.horizon_secs / 60),
                    used: formatBytes(p.used_bytes),
                    low: formatBytes(p.used_low_bytes),
                    high: formatBytes(p.used_high_bytes),
                  }),
                )
                .join(" · ")
            : t("overview.predictionUnavailable", { reason: d.prediction.reason })}
        </p>
      </Panel>

      <Panel className="span-2" title={t("overview.top")}>
        {d.top_processes.length === 0 ? (
          <StateView kind="empty" />
        ) : (
          <ul className="toplist">
            {d.top_processes.map((p) => {
              const r = ratio(p.rss_bytes, total);
              return (
                <li key={p.identity.pid}>
                  <button type="button" className="toplist-item" onClick={() => onProcess(p.identity.pid)}>
                    <span className="name">{p.name}</span>
                    <span className="bar" aria-hidden="true">
                      <span style={{ width: `${(r ?? 0) * 100}%` }} />
                    </span>
                    <span className="num">{formatBytes(p.rss_bytes)}</span>
                  </button>
                </li>
              );
            })}
          </ul>
        )}
        <p className="muted small">{t("overview.topNote")}</p>
        {d.self_usage && <p className="muted small">{t("overview.self", { rss: formatBytes(d.self_usage.rss_bytes) })}</p>}
      </Panel>
    </div>
  );
}
