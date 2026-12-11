import type { Backend } from "./api";
import { createTauriBackend, isTauri } from "./tauri";

export type BackendChoice = { backend: Backend } | { backend: null; reason: string };

/** Pick the real backend inside Tauri. In a plain browser the demo backend
 *  is available only in development builds; `import.meta.env.DEV` is a
 *  compile-time constant, so production bundles do not contain it. */
export async function chooseBackend(): Promise<BackendChoice> {
  if (isTauri()) return { backend: createTauriBackend() };
  if (import.meta.env.DEV) {
    const { createDemoBackend } = await import("./demo");
    return { backend: createDemoBackend() };
  }
  return { backend: null, reason: "AnyRAM's backend is not available: open the desktop app instead of this page." };
}

export type { Backend } from "./api";
export { errorMessage } from "./api";
