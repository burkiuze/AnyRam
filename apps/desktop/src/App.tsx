import { useCallback, useEffect, useMemo, useState, type ReactNode } from "react";
import { Notice, StateView } from "./components/ui";
import { AppContext, useApp, type AppContextValue, type Page } from "./context";
import { I18nProvider, useI18n, type MessageKey } from "./i18n";
import type { Backend } from "./ipc/api";
import { errorMessage } from "./ipc/api";
import type { AppInfo, Config, TickPayload } from "./ipc/types";
import { ageSecs, formatTime } from "./lib/format";
import { useNow } from "./lib/hooks";
import { Developer } from "./pages/Developer";
import { Gaming } from "./pages/Gaming";
import { Health } from "./pages/Health";
import { Optimize } from "./pages/Optimize";
import { Overview } from "./pages/Overview";
import { Processes } from "./pages/Processes";
import { Settings } from "./pages/Settings";

const PAGES: { id: Page; label: MessageKey; icon: string }[] = [
  { id: "overview", label: "nav.overview", icon: "M3 13h4v8H3zM10 8h4v13h-4zM17 3h4v18h-4z" },
  { id: "processes", label: "nav.processes", icon: "M4 5h16v2H4zM4 11h16v2H4zM4 17h16v2H4z" },
  { id: "health", label: "nav.health", icon: "M3 12h4l2-5 4 10 2-5h6" },
  { id: "optimize", label: "nav.optimize", icon: "M12 3l2.5 5 5.5.8-4 3.9.9 5.5L12 15.6 7.1 18.2l.9-5.5-4-3.9 5.5-.8z" },
  { id: "developer", label: "nav.developer", icon: "M8 7l-5 5 5 5M16 7l5 5-5 5" },
  { id: "gaming", label: "nav.gaming", icon: "M6 9h12a3 3 0 013 3v2a3 3 0 01-5 2l-1-1H9l-1 1a3 3 0 01-5-2v-2a3 3 0 013-3z" },
  { id: "settings", label: "nav.settings", icon: "M12 8a4 4 0 100 8 4 4 0 000-8zM12 2v3M12 19v3M2 12h3M19 12h3M5 5l2 2M17 17l2 2M5 19l2-2M17 7l2-2" },
];

function useTheme(theme: Config["ui"]["theme"] | undefined) {
  useEffect(() => {
    const root = document.documentElement;
    const mq = window.matchMedia?.("(prefers-color-scheme: light)");
    const apply = () => {
      const t = theme === "light" || theme === "dark" ? theme : mq?.matches ? "light" : "dark";
      root.dataset.theme = t;
    };
    apply();
    mq?.addEventListener?.("change", apply);
    return () => mq?.removeEventListener?.("change", apply);
  }, [theme]);
}

export function App({ backend }: { backend: Backend }) {
  const [info, setInfo] = useState<AppInfo | null>(null);
  const [config, setConfig] = useState<Config | null>(null);
  const [fatal, setFatal] = useState<string | null>(null);
  const [tick, setTick] = useState<TickPayload | null>(null);
  const [page, setPage] = useState<Page>("overview");
  const [focusPid, setFocusPid] = useState<number | null>(null);
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    let alive = true;
    Promise.all([backend.appInfo(), backend.getConfig()]).then(
      ([i, c]) => {
        if (!alive) return;
        setInfo(i);
        setConfig(c.config);
        setFatal(null);
      },
      (e: unknown) => alive && setFatal(errorMessage(e)),
    );
    return () => {
      alive = false;
    };
  }, [backend, attempt]);

  // One listener for the whole app; removed on unmount.
  useEffect(() => backend.onTick(setTick), [backend]);

  // Tell the backend when nobody is looking so it can sample less often.
  useEffect(() => {
    const onVis = () => void backend.setVisible(document.visibilityState === "visible").catch(() => undefined);
    document.addEventListener("visibilitychange", onVis);
    return () => document.removeEventListener("visibilitychange", onVis);
  }, [backend]);

  useTheme(config?.ui.theme);
  const lang = config?.ui.language ?? "en";
  useEffect(() => {
    document.documentElement.lang = lang;
  }, [lang]);

  const navigate = useCallback((p: Page, pid: number | null = null) => {
    setFocusPid(pid);
    setPage(p);
  }, []);

  const ctx: AppContextValue = useMemo(
    () => ({ backend, info, config, setConfig, tick, seq: tick?.seq ?? -1, navigate, focusPid }),
    [backend, info, config, tick, navigate, focusPid],
  );

  return (
    <I18nProvider lang={lang}>
      {fatal ? (
        <main className="fatal">
          <StateView kind="error" message={fatal} onRetry={() => setAttempt((n) => n + 1)} />
        </main>
      ) : !info || !config ? (
        <main className="fatal">
          <StateView kind="loading" />
        </main>
      ) : (
        <AppContext.Provider value={ctx}>
          <Shell page={page} setPage={(p) => navigate(p)} />
        </AppContext.Provider>
      )}
    </I18nProvider>
  );
}

function Shell({ page, setPage }: { page: Page; setPage: (p: Page) => void }) {
  const { t } = useI18n();
  const { backend, info, config } = useApp();
  const content: Record<Page, ReactNode> = {
    overview: <Overview />,
    processes: <Processes />,
    health: <Health />,
    optimize: <Optimize />,
    developer: <Developer />,
    gaming: <Gaming />,
    settings: <Settings />,
  };
  const title = PAGES.find((p) => p.id === page)?.label ?? "nav.overview";
  return (
    <div className="shell">
      <a className="skip-link" href="#main">
        {t("nav.skip")}
      </a>
      <nav className="sidebar" aria-label={t("nav.label")}>
        <div className="brand">
          <svg viewBox="0 0 24 24" aria-hidden="true" className="brand-mark">
            <rect x="3" y="13" width="3" height="7" rx="1" />
            <rect x="8" y="10" width="3" height="10" rx="1" />
            <rect x="13" y="7" width="3" height="13" rx="1" />
            <rect x="18" y="4" width="3" height="16" rx="1" />
          </svg>
          <span>{t("app.name")}</span>
        </div>
        <ul>
          {PAGES.map((p) => (
            <li key={p.id}>
              <button
                type="button"
                className={`nav-item${p.id === page ? " active" : ""}`}
                aria-current={p.id === page ? "page" : undefined}
                onClick={() => setPage(p.id)}
              >
                <svg viewBox="0 0 24 24" aria-hidden="true">
                  <path d={p.icon} />
                </svg>
                {t(p.label)}
              </button>
            </li>
          ))}
        </ul>
        <footer className="sidebar-foot muted small">
          {info && (
            <>
              <div>AnyRAM {info.anyram_version}</div>
              <div>
                {info.platform.os} · {info.platform.arch}
              </div>
            </>
          )}
        </footer>
      </nav>
      <div className="main-col">
        {backend.kind === "demo" && (
          <div className="demo-banner" role="note">
            <strong>{t("app.demo")}</strong> {t("app.demoDetail")}
          </div>
        )}
        <header className="topbar">
          <h1>{t(title)}</h1>
          <LiveStatus />
        </header>
        <main id="main" className="content" tabIndex={-1}>
          {info?.config_error && page !== "settings" && <Notice tone="warning">{t("settings.invalidFile", { error: info.config_error })}</Notice>}
          {content[page]}
        </main>
      </div>
      {config && !config.ui.privacy_notice_acknowledged && <PrivacyNotice />}
    </div>
  );
}

function LiveStatus() {
  const { t, locale } = useI18n();
  const { tick, backend, config } = useApp();
  const [paused, setPaused] = useState(false);
  const now = useNow(1000);
  const interval = config?.sampling.interval_secs ?? 2;
  const age = ageSecs(tick?.t, now);
  const stale = age !== null && age > Math.max(interval * 3, 10);
  const label = paused ? t("status.paused") : !tick ? t("status.waiting") : stale ? t("status.stale") : t("status.live");
  return (
    <div className="live">
      <span className={`live-dot${paused ? " paused" : stale ? " stale" : tick ? " on" : ""}`} aria-hidden="true" />
      <span role="status" aria-live="polite">
        {label}
      </span>
      {tick && (
        <span className="muted small">
          {t("status.updated", { time: formatTime(tick.t, locale) })} · {t("status.every", { secs: interval })}
        </span>
      )}
      {stale && !paused && age !== null && <span className="muted small">{t("status.staleDetail", { secs: Math.round(age) })}</span>}
      {tick?.gap_before && (
        <span className="tag" title={t("status.gap")}>
          gap
        </span>
      )}
      <button
        type="button"
        className="btn btn-small"
        onClick={() => backend.setPaused(!paused).then((s) => setPaused(s.paused), () => undefined)}
      >
        {paused ? t("status.resume") : t("status.pause")}
      </button>
    </div>
  );
}

function PrivacyNotice() {
  const { t } = useI18n();
  const { backend, config, setConfig } = useApp();
  const h = config?.history;
  return (
    <div className="modal-backdrop">
      <div className="modal" role="dialog" aria-modal="true" aria-labelledby="privacy-title">
        <h2 id="privacy-title">{t("privacy.title")}</h2>
        <p>{t("privacy.body1")}</p>
        <p>{t("privacy.body2", { days: h?.retention_days ?? 7, hours: h?.process_retention_hours ?? 24, quota: h?.quota_mib ?? 100 })}</p>
        <p>{t("privacy.body3")}</p>
        <button
          type="button"
          className="btn btn-primary"
          autoFocus
          onClick={() => backend.acknowledgePrivacy().then((p) => setConfig(p.config), () => undefined)}
        >
          {t("privacy.ok")}
        </button>
      </div>
    </div>
  );
}
