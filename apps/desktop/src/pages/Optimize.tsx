import { useState } from "react";
import { LevelBadge, Notice, Panel, SeverityBadge, StateView } from "../components/ui";
import { useApp } from "../context";
import { useI18n } from "../i18n";
import { errorMessage } from "../ipc/api";
import type { ExportResult } from "../ipc/types";
import { useLoader } from "../lib/hooks";

export function Optimize() {
  const { backend, seq, info } = useApp();
  const { t } = useI18n();
  const state = useLoader(() => backend.recommendations(), seq);
  const procs = useLoader(() => backend.processes(), seq);
  const [exported, setExported] = useState<ExportResult | null>(null);
  const [exportError, setExportError] = useState<string | null>(null);
  const d = state.data;
  if (!d) return state.error ? <StateView kind="error" message={state.error} onRetry={state.reload} /> : <StateView kind="loading" />;
  const nameOf = (pid: number) => procs.data?.processes.find((p) => p.identity.pid === pid)?.name ?? "?";

  return (
    <div className="page-col">
      <Notice tone="info">{t("optimize.intro")}</Notice>
      <Panel
        title={
          <>
            {t("optimize.preview")} <LevelBadge level={d.pressure_level} />
          </>
        }
        actions={
          <button
            type="button"
            className="btn"
            disabled={backend.kind === "demo"}
            onClick={() => {
              setExportError(null);
              backend.exportReport().then(setExported, (e: unknown) => setExportError(errorMessage(e)));
            }}
          >
            {t("optimize.export")}
          </button>
        }
      >
        <p className="muted small">{t("optimize.previewNote")}</p>
        {exported && exported.paths.length > 0 && (
          <Notice tone="success">
            {t("settings.exported", { paths: exported.paths.join(", ") })} {exported.warning}
          </Notice>
        )}
        {exportError && <Notice tone="error">{exportError}</Notice>}
        {d.recommendations.length === 0 ? (
          <StateView kind="empty" message={t("optimize.none")} />
        ) : (
          <ol className="recs">
            {d.recommendations.map((r) => (
              <li key={r.id + (r.action?.target?.pid ?? "")} className={`rec rec-${r.severity}`}>
                <header>
                  <SeverityBadge severity={r.severity} />
                  <h3>{r.title}</h3>
                </header>
                <p>{r.explanation}</p>
                {r.action && (
                  <div className="rec-action">
                    <p>
                      <strong>{r.action.description}</strong>
                    </p>
                    {r.action.target && (
                      <p className="small">
                        {t("optimize.target", { name: nameOf(r.action.target.pid), pid: r.action.target.pid })}
                        {r.action.target.pid === info?.self_pid ? " (AnyRAM)" : ""}
                      </p>
                    )}
                    {r.action.may_lose_data && (
                      <p className="small warn">
                        <span aria-hidden="true">▲ </span>
                        {t("optimize.mayLoseData")}
                      </p>
                    )}
                  </div>
                )}
                {r.expected_benefit && (
                  <p className="small">
                    <strong>{t("optimize.expected")}:</strong> {r.expected_benefit}
                  </p>
                )}
                {r.evidence.length > 0 && (
                  <details>
                    <summary>{t("health.evidence")}</summary>
                    <ul className="plain small">
                      {r.evidence.map((e) => (
                        <li key={e}>{e}</li>
                      ))}
                    </ul>
                    {r.limitations.length > 0 && (
                      <>
                        <h4 className="h4">{t("health.limitations")}</h4>
                        <ul className="plain small muted">
                          {r.limitations.map((e) => (
                            <li key={e}>{e}</li>
                          ))}
                        </ul>
                      </>
                    )}
                  </details>
                )}
              </li>
            ))}
          </ol>
        )}
      </Panel>
    </div>
  );
}
