import { useCallback, useEffect, useRef, useState } from "react";
import { errorMessage } from "../ipc/api";

export interface AsyncState<T> {
  data: T | null;
  error: string | null;
  loading: boolean;
  /** Time of the last successful load (ms). */
  loadedAt: number | null;
  reload: () => void;
}

/**
 * Load data with `fn`, and reload whenever `trigger` changes (e.g. the
 * sample sequence number). A new trigger supersedes a request in flight,
 * and results arriving late or after unmount are ignored. The last good data is kept on error
 * so the page can show it as stale instead of going blank.
 */
export function useLoader<T>(fn: () => Promise<T>, trigger: unknown, enabled = true): AsyncState<T> {
  const [data, setData] = useState<T | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadedAt, setLoadedAt] = useState<number | null>(null);
  const [manual, setManual] = useState(0);
  const inFlight = useRef(false);
  const fnRef = useRef(fn);
  useEffect(() => {
    fnRef.current = fn;
  });

  useEffect(() => {
    if (!enabled || inFlight.current) return;
    let alive = true;
    inFlight.current = true;
    fnRef
      .current()
      .then((d) => {
        if (!alive) return;
        setData(d);
        setError(null);
        setLoadedAt(Date.now());
      })
      .catch((e: unknown) => {
        if (alive) setError(errorMessage(e));
      })
      .finally(() => {
        inFlight.current = false;
        if (alive) setLoading(false);
      });
    return () => {
      alive = false;
      inFlight.current = false;
    };
  }, [trigger, manual, enabled]);

  const reload = useCallback(() => setManual((n) => n + 1), []);
  return { data, error, loading, loadedAt, reload };
}

/** Current time, updated every `ms` milliseconds (for "stale" displays). */
export function useNow(ms = 1000): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const id = window.setInterval(() => setNow(Date.now()), ms);
    return () => window.clearInterval(id);
  }, [ms]);
  return now;
}
