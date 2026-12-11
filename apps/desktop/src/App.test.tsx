import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { App } from "./App";
import { I18nProvider } from "./i18n";
import type { Backend } from "./ipc/api";
import { createDemoBackend } from "./ipc/demo";
import type { Overview } from "./ipc/types";
import { OverviewBody } from "./pages/Overview";
import overviewFixture from "./ipc/__contract__/overview.json";

afterEach(cleanup);

// jsdom lacks these browser APIs.
window.matchMedia ??= ((q: string) => ({ matches: false, media: q, addEventListener() {}, removeEventListener() {} })) as unknown as typeof window.matchMedia;

describe("App", () => {
  it("labels demo data, shows the privacy notice once and navigates", async () => {
    const backend = createDemoBackend();
    const ack = vi.spyOn(backend, "acknowledgePrivacy");
    render(<App backend={backend} />);
    expect(await screen.findByText("Demo data — not your computer")).toBeTruthy();
    const dialog = await screen.findByRole("dialog");
    expect(dialog.textContent).toContain("never closes programs");
    fireEvent.click(screen.getByRole("button", { name: "Got it" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(ack).toHaveBeenCalledOnce();
    fireEvent.click(screen.getByRole("button", { name: "Optimize" }));
    expect(await screen.findByText(/Suggestions only/)).toBeTruthy();
    expect(screen.getByRole("button", { name: "Optimize" }).getAttribute("aria-current")).toBe("page");
  });

  it("shows an IPC error with a working retry instead of a blank page", async () => {
    const demo = createDemoBackend();
    let fail = true;
    const backend: Backend = {
      ...demo,
      appInfo: () => (fail ? Promise.reject({ code: "unavailable", message: "engine not running" }) : demo.appInfo()),
    };
    render(<App backend={backend} />);
    expect((await screen.findByRole("alert")).textContent).toContain("engine not running");
    fail = false;
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    });
    expect(await screen.findByText("Demo data — not your computer")).toBeTruthy();
  });

  it("unsubscribes from ticks on unmount", () => {
    const demo = createDemoBackend();
    const off = vi.fn();
    const backend: Backend = { ...demo, onTick: () => off };
    const { unmount } = render(<App backend={backend} />);
    unmount();
    expect(off).toHaveBeenCalled();
  });
});

describe("Overview", () => {
  const base = overviewFixture as unknown as Overview;

  it("explains unsupported metrics instead of showing zero", () => {
    const snap = base.snapshot;
    if (!snap) throw new Error("fixture has a snapshot");
    const d: Overview = {
      ...base,
      snapshot: {
        ...snap,
        swap_used_bytes: { value: null, status: "unsupported", reason: "swap is not reported on this platform" },
      },
    };
    render(
      <I18nProvider lang="en">
        <OverviewBody d={d} windowSecs={300} setWindowSecs={() => {}} error={null} onProcess={() => {}} />
      </I18nProvider>,
    );
    expect(screen.getAllByText("swap is not reported on this platform").length).toBeGreaterThan(0);
  });

  it("shows stale data with a warning when a refresh failed", () => {
    render(
      <I18nProvider lang="tr">
        <OverviewBody d={base} windowSecs={300} setWindowSecs={() => {}} error="bağlantı kesildi" onProcess={() => {}} />
      </I18nProvider>,
    );
    expect(screen.getByText("bağlantı kesildi")).toBeTruthy();
    expect(screen.getByText("Kullanılabilir")).toBeTruthy();
  });
});
