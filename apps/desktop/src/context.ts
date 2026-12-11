import { createContext, useContext } from "react";
import type { Backend } from "./ipc/api";
import type { AppInfo, Config, TickPayload } from "./ipc/types";

export type Page = "overview" | "processes" | "health" | "optimize" | "developer" | "gaming" | "settings";

export interface AppContextValue {
  backend: Backend;
  info: AppInfo | null;
  config: Config | null;
  setConfig: (c: Config) => void;
  /** Latest tick; `seq` changes on every sample and drives page reloads. */
  tick: TickPayload | null;
  seq: number;
  navigate: (page: Page, focusPid?: number | null) => void;
  /** PID handed over by another page (e.g. Overview → Processes). */
  focusPid: number | null;
}

export const AppContext = createContext<AppContextValue | null>(null);

export function useApp(): AppContextValue {
  const v = useContext(AppContext);
  if (!v) throw new Error("useApp outside AppContext");
  return v;
}
