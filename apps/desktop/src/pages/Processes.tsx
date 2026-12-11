import { useEffect, useMemo, useState } from "react";
import { LineChart } from "../components/LineChart";
import { filterProcesses, ProcessTable, sortProcesses, type SortState } from "../components/ProcessTable";
import { Notice, StateView } from "../components/ui";
import { useApp } from "../context";
import { useI18n, type MessageKey } from "../i18n";
import type { ProcessIdentity, ProcessSample, ProcessView } from "../ipc/types";
import { pairSeries } from "../lib/chart";
import { formatBytes, formatDateTime, formatPercent, formatRate, formatTime, formatBytesTick } from "../lib/format";
import { useLoader } from "../lib/hooks";

export function Processes() {
  const { backend, seq, focusPid } = useApp();
  const { t } = useI18n();
  const state = useLoader(() => backend.processes(), seq);
  const [query, setQuery] = useState("");
  const [mine, setMine] = useState(false);
  const [sort, setSort] = useState<SortState>({ key: "memory", desc: true });
  const [picked, setPicked] = useState<ProcessIdentity | null>(null);
  const [dismissed, setDismissed] = useState(false);

  const all = useMemo(() => state.data?.processes ?? [], [state.data]);
  // A PID handed over by another page selects that process until the user
  // picks another one or closes the drawer.
  const focused = focusPid != null && !dismissed ? (all.find((x) => x.identity.pid === focusPid)?.identity ?? null) : null;
  const selected = picked ?? focused;
  const setSelected = (id: ProcessIdentity | null) => {
    setPicked(id);
    if (id === null) setDismissed(true);
  };
  const shown = useMemo(() => sortProcesses(filterProcesses(all, query, mine), sort), [all, query, mine, sort]);

  if (!state.data) {
    return state.error ? <StateView kind="error" message={state.error} onRetry={state.reload} /> : <StateView kind="loading" />;
  }
  return (
    <div className={`split${selected ? " with-drawer" : ""}`}>
      <div className="split-main">
        <div className="toolbar">
          <input
            type="search"
            className="input"
            placeholder={t("processes.search")}
            aria-label={t("processes.search")}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
          />
          <label className="check">
            <input type="checkbox" checked={mine} onChange={(e) => setMine(e.target.checked)} />
            {t("processes.filterMine")}
          </label>
          <span className="muted small" aria-live="polite">
            {t("processes.count", { shown: shown.length, total: all.length })}
          </span>
        </div>
        {state.error && <Notice tone="warning">{state.error}</Notice>}
        {shown.length === 0 ? (
          <StateView kind="empty" message={t("processes.empty")} />
        ) : (
          <ProcessTable
            processes={shown}
            sort={sort}
            onSort={setSort}
            selected={selected?.pid ?? null}
            onSelect={(p: ProcessView) => setSelected(p.identity)}
          />
        )}
        <p className="muted small">
          {t("processes.cpuScale")} {t("overview.topNote")}
        </p>
        {state.data.note && <p className="muted small">{state.data.note}</p>}
      </div>
      {selected && <ProcessDrawer identity={selected} onClose={() => setSelected(null)} />}
    </div>
  );
}

function Row({ label, value, explain }: { label: string; value: string; explain?: string }) {
  return (
    <>
      <dt title={explain}>{label}</dt>
      <dd>{value}</dd>
    </>
  );
}

export function ProcessFacts({ p }: { p: ProcessSample }) {
  const { t, locale } = useI18n();
  return (
    <dl className="facts">
      <Row label={t("processes.col.pid")} value={String(p.identity.pid)} />
      <Row label={t("processes.parent")} value={p.parent_pid !== null ? String(p.parent_pid) : "—"} />
      <Row
        label={t("processes.startTime")}
        value={p.identity.start_time_ms !== null ? formatDateTime(new Date(p.identity.start_time_ms).toISOString(), locale) : "—"}
      />
      <Row label="RSS" value={formatBytes(p.rss_bytes)} explain={t("explain.rss")} />
      <Row label="Anon" value={formatBytes(p.anon_rss_bytes)} explain={t("explain.anon")} />
      <Row label="PSS" value={formatBytes(p.pss_bytes)} explain={t("explain.pss")} />
      <Row label="USS" value={formatBytes(p.uss_bytes)} explain={t("explain.uss")} />
      <Row label="Private commit" value={formatBytes(p.private_commit_bytes)} explain={t("explain.private_commit")} />
      <Row label="Swap" value={formatBytes(p.swap_bytes)} explain={t("explain.swap")} />
      <Row label="Virtual" value={formatBytes(p.virtual_bytes)} explain={t("explain.virtual")} />
      <Row label={t("processes.col.cpu")} value={formatPercent(p.cpu_percent)} />
      <Row label={t("processes.col.access")} value={t(`access.${p.access}` as MessageKey)} />
    </dl>
  );
}

function ProcessDrawer({ identity, onClose }: { identity: ProcessIdentity; onClose: () => void }) {
  const { backend, seq, navigate } = useApp();
  const { t, locale } = useI18n();
  // Detailed reads (smaps etc.) are more expensive: refresh every 5th sample.
  const slowTick = Math.floor(seq / 5);
  const state = useLoader(
    () => backend.inspectProcess(identity.pid, identity.start_time_ms),
    `${identity.pid}-${identity.start_time_ms}-${slowTick}`,
  );
  const d = state.data;

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  return (
    <aside className="drawer" aria-label={t("processes.details")}>
      <header className="drawer-head">
        <h2>{d?.sample?.name ?? `PID ${identity.pid}`}</h2>
        <button type="button" className="btn btn-ghost" onClick={onClose} aria-label={t("processes.close")}>
          ✕
        </button>
      </header>
      {!d ? (
        <StateView kind={state.error ? "error" : "loading"} message={state.error ?? undefined} />
      ) : (
        <>
          {!d.sample && <Notice tone="warning">{t("processes.exited")}</Notice>}
          {d.sample && d.sample.access !== "full" && <Notice tone="info">{t("processes.denied")}</Notice>}
          {d.sample && <ProcessFacts p={d.sample} />}
          {d.series.length > 1 && (
            <LineChart
              title={t("processes.growthChart")}
              description={`${d.metric ?? ""}`}
              height={150}
              formatY={formatBytesTick}
              formatX={(ms) => formatTime(new Date(ms).toISOString(), locale)}
              series={[{ id: "m", label: d.metric ?? "memory", color: "var(--series-1)", area: true, points: pairSeries(d.series) }]}
            />
          )}
          {d.metric && <p className="muted small">{t(`explain.${d.metric}` as MessageKey)}</p>}
          {d.growth && (
            <div className="growth-mini">
              <strong>{d.growth.label}</strong>
              {d.growth.rate_bytes_per_sec !== null && <span> · {formatRate(d.growth.rate_bytes_per_sec)}</span>}
            </div>
          )}
          {d.sample && identity.start_time_ms !== null && (
            <button type="button" className="btn" onClick={() => void backend.watchProcess(identity.pid, identity.start_time_ms).then(() => navigate("developer"))}>
              {t("processes.watch")}
            </button>
          )}
        </>
      )}
    </aside>
  );
}
