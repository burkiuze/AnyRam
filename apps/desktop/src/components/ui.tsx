import type { ReactNode } from "react";
import { useI18n, type MessageKey } from "../i18n";
import type { Metric, PressureLevel, Severity } from "../ipc/types";

export function Panel({ title, actions, children, className }: { title?: ReactNode; actions?: ReactNode; children: ReactNode; className?: string }) {
  return (
    <section className={`panel ${className ?? ""}`}>
      {(title || actions) && (
        <header className="panel-head">
          {title && <h2>{title}</h2>}
          {actions && <div className="panel-actions">{actions}</div>}
        </header>
      )}
      {children}
    </section>
  );
}

const LEVEL_ICON: Record<PressureLevel, string> = {
  unknown: "?",
  normal: "●",
  elevated: "▲",
  high: "■",
  critical: "✖",
};

/** Pressure level as icon + text + color: never color alone. */
export function LevelBadge({ level, large }: { level: PressureLevel | null; large?: boolean }) {
  const { t } = useI18n();
  const l = level ?? "unknown";
  return (
    <span className={`level level-${l}${large ? " level-large" : ""}`}>
      <span aria-hidden="true">{LEVEL_ICON[l]}</span> {t(`level.${l}` as MessageKey)}
    </span>
  );
}

export function SeverityBadge({ severity }: { severity: Severity }) {
  const { t } = useI18n();
  const icon = severity === "critical" ? "✖" : severity === "warning" ? "▲" : "ℹ";
  return (
    <span className={`severity severity-${severity}`}>
      <span aria-hidden="true">{icon}</span> {t(`severity.${severity}` as MessageKey)}
    </span>
  );
}

/** A metric value that explains itself when it is not available. */
export function MetricText({ metric, format }: { metric: Metric<number> | undefined | null; format: (v: number) => string }) {
  const { t } = useI18n();
  if (!metric) return <span className="muted">—</span>;
  if (metric.value !== null && metric.status === "available") {
    const hint = metric.quality && metric.quality !== "exact" ? metric.reason ?? metric.quality : metric.source;
    return <span title={hint ? t("common.source", { source: hint }) : undefined}>{format(metric.value)}</span>;
  }
  const reason = metric.reason ?? t("state.unavailable");
  return (
    <span className="muted unavailable" title={reason}>
      — <span className="visually-hidden">{reason}</span>
    </span>
  );
}

export function StatTile({ label, value, sub, note }: { label: string; value: ReactNode; sub?: ReactNode; note?: string }) {
  return (
    <div className="stat" title={note}>
      <div className="stat-label">{label}</div>
      <div className="stat-value">{value}</div>
      {sub && <div className="stat-sub">{sub}</div>}
    </div>
  );
}

export function StateView({ kind, message, onRetry }: { kind: "loading" | "empty" | "error" | "unavailable"; message?: string; onRetry?: () => void }) {
  const { t } = useI18n();
  const text =
    message ??
    (kind === "loading" ? t("app.loading") : kind === "empty" ? t("state.empty") : kind === "error" ? t("state.error") : t("state.unavailable"));
  return (
    <div className={`state state-${kind}`} role={kind === "error" ? "alert" : "status"}>
      {kind === "loading" && <span className="spinner" aria-hidden="true" />}
      <span>{text}</span>
      {onRetry && (
        <button type="button" className="btn btn-small" onClick={onRetry}>
          {t("app.retry")}
        </button>
      )}
    </div>
  );
}

export function Notice({ tone, children }: { tone: "info" | "warning" | "error" | "success"; children: ReactNode }) {
  const icon = tone === "error" ? "✖" : tone === "warning" ? "▲" : tone === "success" ? "✓" : "ℹ";
  return (
    <div className={`notice notice-${tone}`} role={tone === "error" ? "alert" : "status"}>
      <span aria-hidden="true">{icon}</span>
      <div>{children}</div>
    </div>
  );
}

/** Horizontal usage bar: used / cache / free segments, with a text legend. */
export function UsageBar({ segments, label }: { segments: { key: string; label: string; value: number; className: string }[]; label: string }) {
  const total = segments.reduce((a, s) => a + Math.max(0, s.value), 0);
  return (
    <div className="usage" role="img" aria-label={label}>
      <div className="usage-track">
        {total > 0 &&
          segments.map((s) => (
            <div key={s.key} className={`usage-seg ${s.className}`} style={{ width: `${(Math.max(0, s.value) / total) * 100}%` }} />
          ))}
      </div>
    </div>
  );
}
