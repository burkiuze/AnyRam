import { useState, type KeyboardEvent, type UIEvent } from "react";
import { useI18n, type MessageKey } from "../i18n";
import type { ProcessView } from "../ipc/types";
import { formatBytes, formatPercent } from "../lib/format";

export type SortKey = "name" | "pid" | "memory" | "private" | "cpu";
export interface SortState {
  key: SortKey;
  desc: boolean;
}

export function privateBytes(p: ProcessView): number | null {
  return p.uss_bytes ?? p.private_working_set_bytes ?? p.private_commit_bytes ?? p.anon_rss_bytes ?? null;
}

export function filterProcesses(list: ProcessView[], query: string, mineOnly: boolean): ProcessView[] {
  const q = query.trim().toLowerCase();
  return list.filter((p) => {
    if (mineOnly && p.owned_by_current_user !== true) return false;
    if (!q) return true;
    return p.name.toLowerCase().includes(q) || String(p.identity.pid) === q;
  });
}

export function sortProcesses(list: ProcessView[], sort: SortState): ProcessView[] {
  const val = (p: ProcessView): number | string | null => {
    switch (sort.key) {
      case "name":
        return p.name.toLowerCase();
      case "pid":
        return p.identity.pid;
      case "memory":
        return p.rss_bytes;
      case "private":
        return privateBytes(p);
      case "cpu":
        return p.cpu_percent;
    }
  };
  return [...list].sort((a, b) => {
    const x = val(a);
    const y = val(b);
    // Missing values always sort last, whatever the direction.
    if (x === null && y === null) return a.identity.pid - b.identity.pid;
    if (x === null) return 1;
    if (y === null) return -1;
    const c = x < y ? -1 : x > y ? 1 : 0;
    return (sort.desc ? -c : c) || a.identity.pid - b.identity.pid;
  });
}

const ROW_H = 34;
const OVERSCAN = 8;

interface Props {
  processes: ProcessView[];
  sort: SortState;
  onSort: (s: SortState) => void;
  selected: number | null;
  onSelect: (p: ProcessView) => void;
  height?: number;
}

const COLS: { key: SortKey | null; label: MessageKey; numeric?: boolean }[] = [
  { key: "name", label: "processes.col.name" },
  { key: "pid", label: "processes.col.pid", numeric: true },
  { key: "memory", label: "processes.col.memory", numeric: true },
  { key: "private", label: "processes.col.private", numeric: true },
  { key: "cpu", label: "processes.col.cpu", numeric: true },
  { key: null, label: "processes.col.trend" },
  { key: null, label: "processes.col.access" },
];

/** Virtualised, keyboard-navigable process table. Only visible rows are
 *  rendered, so thousands of processes stay cheap. */
export function ProcessTable({ processes, sort, onSort, selected, onSelect, height = 480 }: Props) {
  const { t } = useI18n();
  const [scrollTop, setScrollTop] = useState(0);
  const first = Math.max(0, Math.floor(scrollTop / ROW_H) - OVERSCAN);
  const count = Math.ceil(height / ROW_H) + OVERSCAN * 2;
  const visible = processes.slice(first, first + count);

  function header(col: (typeof COLS)[number]) {
    const label = t(col.label);
    if (!col.key) return <span>{label}</span>;
    const key = col.key;
    const active = sort.key === key;
    return (
      <button
        type="button"
        className={`th-sort${active ? " active" : ""}`}
        onClick={() => onSort({ key, desc: active ? !sort.desc : key !== "name" })}
        aria-label={t("processes.sortBy", { col: label })}
      >
        {label}
        {active && <span aria-hidden="true">{sort.desc ? " ▼" : " ▲"}</span>}
      </button>
    );
  }

  function onKey(e: KeyboardEvent<HTMLDivElement>, index: number) {
    const go = (i: number) => {
      const p = processes[Math.max(0, Math.min(processes.length - 1, i))];
      if (p) {
        onSelect(p);
        const el = document.getElementById(`proc-row-${p.identity.pid}`);
        el?.focus();
      }
    };
    if (e.key === "ArrowDown") {
      e.preventDefault();
      go(index + 1);
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      go(index - 1);
    } else if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      const p = processes[index];
      if (p) onSelect(p);
    }
  }

  return (
    <div className="ptable" role="table" aria-rowcount={processes.length + 1} aria-label={t("processes.title")}>
      <div className="ptable-row ptable-head" role="row" aria-rowindex={1}>
        {COLS.map((c) => (
          <div
            key={c.label}
            role="columnheader"
            className={c.numeric ? "num" : undefined}
            aria-sort={c.key && sort.key === c.key ? (sort.desc ? "descending" : "ascending") : undefined}
          >
            {header(c)}
          </div>
        ))}
      </div>
      <div
        className="ptable-body"
        style={{ height }}
        onScroll={(e: UIEvent<HTMLDivElement>) => setScrollTop(e.currentTarget.scrollTop)}
        role="rowgroup"
      >
        <div style={{ height: processes.length * ROW_H, position: "relative" }}>
          {visible.map((p, i) => {
            const index = first + i;
            const isSel = selected === p.identity.pid;
            return (
              <div
                key={`${p.identity.pid}-${p.identity.start_time_ms ?? "x"}`}
                id={`proc-row-${p.identity.pid}`}
                role="row"
                aria-rowindex={index + 2}
                aria-selected={isSel}
                tabIndex={isSel || (selected === null && index === 0) ? 0 : -1}
                className={`ptable-row${isSel ? " selected" : ""}`}
                style={{ transform: `translateY(${index * ROW_H}px)` }}
                onClick={() => onSelect(p)}
                onKeyDown={(e) => onKey(e, index)}
              >
                <div role="cell" className="name" title={p.name}>
                  {p.name}
                </div>
                <div role="cell" className="num">
                  {p.identity.pid}
                </div>
                <div role="cell" className="num">
                  {formatBytes(p.rss_bytes)}
                </div>
                <div role="cell" className="num">
                  {formatBytes(privateBytes(p))}
                </div>
                <div role="cell" className="num">
                  {formatPercent(p.cpu_percent)}
                </div>
                <div role="cell">{p.trend ? <TrendText trend={p.trend} /> : <span className="muted">—</span>}</div>
                <div role="cell" className={`access access-${p.access}`}>
                  {t(`access.${p.access}` as MessageKey)}
                </div>
              </div>
            );
          })}
        </div>
      </div>
    </div>
  );
}

export function TrendText({ trend }: { trend: "rising" | "stable" | "falling" }) {
  const { t } = useI18n();
  const icon = trend === "rising" ? "↗" : trend === "falling" ? "↘" : "→";
  return (
    <span className={`trend trend-${trend}`}>
      <span aria-hidden="true">{icon}</span> {t(`trend.${trend}` as MessageKey)}
    </span>
  );
}
