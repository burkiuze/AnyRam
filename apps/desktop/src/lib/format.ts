// Formatting helpers. Units are IEC (KiB, MiB, GiB = powers of 1024) and
// always labelled; `null` renders as an explicit "not available" marker.

export const NA = "—";
const UNITS = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"];

export function formatBytes(bytes: number | null | undefined, digits = 1): string {
  if (bytes === null || bytes === undefined || !Number.isFinite(bytes)) return NA;
  const neg = bytes < 0;
  let v = Math.abs(bytes);
  let i = 0;
  while (v >= 1024 && i < UNITS.length - 1) {
    v /= 1024;
    i += 1;
  }
  const text = i === 0 ? `${Math.round(v)} B` : `${v.toFixed(digits)} ${UNITS[i]}`;
  return neg ? `−${text}` : text;
}

export function formatPercent(v: number | null | undefined, digits = 1): string {
  if (v === null || v === undefined || !Number.isFinite(v)) return NA;
  return `${v.toFixed(digits)}%`;
}

export function ratio(part: number | null | undefined, whole: number | null | undefined): number | null {
  if (part == null || whole == null || whole <= 0) return null;
  return Math.min(1, Math.max(0, part / whole));
}

export function formatRate(bytesPerSec: number | null | undefined): string {
  if (bytesPerSec === null || bytesPerSec === undefined || !Number.isFinite(bytesPerSec)) return NA;
  const perMin = (bytesPerSec * 60) / 1024 ** 2;
  const sign = perMin > 0 ? "+" : perMin < 0 ? "−" : "";
  return `${sign}${Math.abs(perMin).toFixed(2)} MiB/min`;
}

export function formatDuration(secs: number | null | undefined): string {
  if (secs === null || secs === undefined || !Number.isFinite(secs) || secs < 0) return NA;
  const s = Math.round(secs);
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const r = s % 60;
  if (h > 0) return `${h}h ${m}m`;
  if (m > 0) return `${m}m ${r}s`;
  return `${r}s`;
}

export function formatTime(iso: string | null | undefined, locale: string): string {
  if (!iso) return NA;
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return NA;
  return d.toLocaleTimeString(locale, { hour: "2-digit", minute: "2-digit", second: "2-digit" });
}

export function formatDateTime(iso: string | null | undefined, locale: string): string {
  if (!iso) return NA;
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return NA;
  return d.toLocaleString(locale);
}

/** Seconds since `iso`, or null. */
export function ageSecs(iso: string | null | undefined, now = Date.now()): number | null {
  if (!iso) return null;
  const t = new Date(iso).getTime();
  return Number.isNaN(t) ? null : Math.max(0, (now - t) / 1000);
}

/** Axis label: no decimals for round values, one otherwise (1.5 GiB). */
export function formatBytesTick(bytes: number): string {
  if (bytes <= 0) return "0 B";
  const i = Math.min(UNITS.length - 1, Math.floor(Math.log(bytes) / Math.log(1024)));
  const v = bytes / 1024 ** i;
  return formatBytes(bytes, Number.isInteger(Math.round(v * 10) / 10) ? 0 : 1);
}
