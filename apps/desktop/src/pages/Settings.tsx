import { useState } from "react";
import { Notice, Panel } from "../components/ui";
import { useApp } from "../context";
import { useI18n, type MessageKey } from "../i18n";
import { errorMessage } from "../ipc/api";
import type { Config, ExportFormat, Language, Theme } from "../ipc/types";
import { formatBytes, formatDateTime } from "../lib/format";
import { useLoader } from "../lib/hooks";

type Msg = { tone: "success" | "error"; text: string } | null;

export function Settings() {
  const { backend, config, setConfig, info } = useApp();
  const { t, locale } = useI18n();
  const [draft, setDraft] = useState<Config | null>(config);
  const [msg, setMsg] = useState<Msg>(null);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [statsNonce, setStatsNonce] = useState(0);
  const stats = useLoader(() => backend.historyStats(), statsNonce);
  const cfgPayload = useLoader(() => backend.getConfig(), 0);

  // Reset the draft when the saved config changes (render-time sync).
  const [base, setBase] = useState(config);
  if (base !== config) {
    setBase(config);
    setDraft(config);
  }
  if (!draft) return null;

  const update = (fn: (c: Config) => Config) => setDraft((d) => (d ? fn(structuredClone(d)) : d));
  const save = () => {
    setMsg(null);
    backend.saveConfig(draft).then(
      (p) => {
        setConfig(p.config);
        setMsg({ tone: "success", text: t("settings.saved") });
      },
      (e: unknown) => setMsg({ tone: "error", text: errorMessage(e) }),
    );
  };
  const exportHistory = (format: ExportFormat) => {
    setMsg(null);
    backend.historyExport(format).then(
      (r) => setMsg({ tone: "success", text: `${t("settings.exported", { paths: r.paths.join(", ") })} ${r.warning}` }),
      (e: unknown) => setMsg({ tone: "error", text: errorMessage(e) }),
    );
  };
  const del = () => {
    setConfirmDelete(false);
    backend.historyDelete(true).then(
      () => {
        setStatsNonce((n) => n + 1);
        setMsg({ tone: "success", text: t("settings.deleted") });
      },
      (e: unknown) => setMsg({ tone: "error", text: errorMessage(e) }),
    );
  };
  const pct = (v: number) => Math.round(v * 1000) / 10;
  const st = stats.data?.stats ?? null;
  const fileError = cfgPayload.data?.error ?? info?.config_error ?? null;

  return (
    <div className="page-grid">
      <div className="span-2">
        {fileError && <Notice tone="warning">{t("settings.invalidFile", { error: fileError })}</Notice>}
        {msg && <Notice tone={msg.tone}>{msg.text}</Notice>}
      </div>
      <Panel title={t("settings.appearance")}>
        <div className="form-grid">
          <label>
            {t("settings.theme")}
            <select className="input" value={draft.ui.theme} onChange={(e) => update((c) => ({ ...c, ui: { ...c.ui, theme: e.target.value as Theme } }))}>
              {(["system", "dark", "light"] as Theme[]).map((v) => (
                <option key={v} value={v}>
                  {t(`settings.theme.${v}` as MessageKey)}
                </option>
              ))}
            </select>
          </label>
          <label>
            {t("settings.language")}
            <select className="input" value={draft.ui.language} onChange={(e) => update((c) => ({ ...c, ui: { ...c.ui, language: e.target.value as Language } }))}>
              <option value="en">English</option>
              <option value="tr">Türkçe</option>
            </select>
          </label>
          <p className="muted small">{t("settings.closeBehavior")}</p>
        </div>
      </Panel>

      <Panel title={t("settings.sampling")}>
        <div className="form-grid">
          <label>
            {t("settings.interval")}
            <input
              className="input"
              type="number"
              min={1}
              max={60}
              value={draft.sampling.interval_secs}
              onChange={(e) => update((c) => ({ ...c, sampling: { ...c.sampling, interval_secs: Number(e.target.value) } }))}
            />
          </label>
          <label>
            {t("settings.lowPower")}
            <input
              className="input"
              type="number"
              min={1}
              max={60}
              value={draft.sampling.low_power_interval_secs}
              onChange={(e) => update((c) => ({ ...c, sampling: { ...c.sampling, low_power_interval_secs: Number(e.target.value) } }))}
            />
          </label>
        </div>
      </Panel>

      <Panel title={t("settings.history")}>
        <div className="form-grid">
          <label className="check">
            <input
              type="checkbox"
              checked={draft.history.enabled}
              onChange={(e) => update((c) => ({ ...c, history: { ...c.history, enabled: e.target.checked } }))}
            />
            {t("settings.historyEnabled")}
          </label>
          <label>
            {t("settings.retention")}
            <input
              className="input"
              type="number"
              min={1}
              max={365}
              value={draft.history.retention_days}
              onChange={(e) => update((c) => ({ ...c, history: { ...c.history, retention_days: Number(e.target.value) } }))}
            />
          </label>
          <label>
            {t("settings.quota")}
            <input
              className="input"
              type="number"
              min={10}
              max={10240}
              value={draft.history.quota_mib}
              onChange={(e) => update((c) => ({ ...c, history: { ...c.history, quota_mib: Number(e.target.value) } }))}
            />
          </label>
          <p className="muted small">{t("settings.privacy")}</p>
        </div>
      </Panel>

      <Panel title={t("settings.thresholds")}>
        <p className="muted small">{t("settings.thresholdsHint")}</p>
        <div className="form-row">
          {(["level.elevated", "level.high", "level.critical"] as const).map((key, i) => (
            <label key={key}>
              {t(key)} (%)
              <input
                className="input"
                type="number"
                min={1}
                max={90}
                step={0.5}
                value={pct(draft.pressure.available_ratio[i] ?? 0)}
                onChange={(e) =>
                  update((c) => {
                    const r = [...c.pressure.available_ratio] as [number, number, number];
                    r[i] = Number(e.target.value) / 100;
                    return { ...c, pressure: { ...c.pressure, available_ratio: r } };
                  })
                }
              />
            </label>
          ))}
        </div>
      </Panel>

      <div className="span-2 save-row">
        <button type="button" className="btn btn-primary" onClick={save}>
          {t("settings.save")}
        </button>
      </div>

      <Panel title={t("settings.data")}>
        <dl className="facts">
          <dt>{t("settings.dbPath")}</dt>
          <dd className="break">{info?.database_path ?? "—"}</dd>
          <dt>{t("settings.dbSize")}</dt>
          <dd>{st ? formatBytes(st.size_bytes) : "—"}</dd>
          <dt>{t("settings.dbRange")}</dt>
          <dd>{st?.oldest ? `${formatDateTime(st.oldest, locale)} – ${formatDateTime(st.newest, locale)}` : "—"}</dd>
        </dl>
        {stats.data?.status.error && <Notice tone="warning">{stats.data.status.error}</Notice>}
        <div className="toolbar">
          <button type="button" className="btn" disabled={backend.kind === "demo"} onClick={() => exportHistory("json")}>
            {t("settings.export")} (JSON)
          </button>
          <button type="button" className="btn" disabled={backend.kind === "demo"} onClick={() => exportHistory("csv")}>
            {t("settings.export")} (CSV)
          </button>
          {!confirmDelete ? (
            <button type="button" className="btn btn-danger" onClick={() => setConfirmDelete(true)}>
              {t("settings.delete")}
            </button>
          ) : (
            <span className="confirm" role="alertdialog" aria-label={t("settings.deleteConfirm")}>
              <span>{t("settings.deleteConfirm")}</span>
              <button type="button" className="btn btn-danger" onClick={del}>
                {t("common.confirm")}
              </button>
              <button type="button" className="btn btn-ghost" onClick={() => setConfirmDelete(false)}>
                {t("common.cancel")}
              </button>
            </span>
          )}
        </div>
      </Panel>

      <Panel title={t("settings.about")}>
        <p>
          <strong>{t("app.name")}</strong> — {t("settings.version", { version: info?.anyram_version ?? "?" })}
        </p>
        <p className="muted small">{t("app.tagline")}</p>
        {info && (
          <p className="small">
            {t("settings.platform")}: {info.platform.os_version ?? info.platform.os} · {info.platform.arch} · {info.platform.logical_cpus} CPU ·{" "}
            {info.platform.adapter}
          </p>
        )}
        <p className="muted small">{t("settings.license")}</p>
        {info && (
          <details>
            <summary>{t("settings.capabilities")}</summary>
            <table className="table small">
              <tbody>
                {info.capabilities.map((c) => (
                  <tr key={c.name}>
                    <th scope="row">{c.name}</th>
                    <td className={c.status === "available" ? "ok" : "muted"}>
                      {c.status === "available" ? "✓" : "✕"} {c.status}
                    </td>
                    <td className="muted">{c.reason ?? c.source ?? ""}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </details>
        )}
      </Panel>
    </div>
  );
}
