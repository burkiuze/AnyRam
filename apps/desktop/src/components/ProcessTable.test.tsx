import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { ProcessView } from "../ipc/types";
import { filterProcesses, ProcessTable, sortProcesses } from "./ProcessTable";

function proc(pid: number, name: string, rss: number | null, cpu: number | null = 1, mine = true): ProcessView {
  return {
    identity: { pid, start_time_ms: 1000 + pid },
    parent_pid: 1,
    name,
    rss_bytes: rss,
    virtual_bytes: null,
    anon_rss_bytes: null,
    swap_bytes: null,
    private_commit_bytes: null,
    private_working_set_bytes: null,
    pss_bytes: null,
    uss_bytes: null,
    page_faults: null,
    cpu_percent: cpu,
    status: null,
    owned_by_current_user: mine,
    access: rss === null ? "denied" : "full",
    trend: null,
  };
}

afterEach(cleanup);

const list = [proc(3, "beta", 300), proc(1, "Alpha", 100, 9), proc(2, "gamma", null, null, false), proc(4, "delta", 300)];

describe("process sorting and filtering", () => {
  it("sorts by memory descending with missing values last", () => {
    expect(sortProcesses(list, { key: "memory", desc: true }).map((p) => p.identity.pid)).toEqual([3, 4, 1, 2]);
    expect(sortProcesses(list, { key: "memory", desc: false }).map((p) => p.identity.pid)).toEqual([1, 3, 4, 2]);
  });
  it("sorts by name case-insensitively and by cpu", () => {
    expect(sortProcesses(list, { key: "name", desc: false }).map((p) => p.name)).toEqual(["Alpha", "beta", "delta", "gamma"]);
    expect(sortProcesses(list, { key: "cpu", desc: true })[0]?.name).toBe("Alpha");
  });
  it("filters by name, exact PID and ownership", () => {
    expect(filterProcesses(list, "ALP", false).map((p) => p.identity.pid)).toEqual([1]);
    expect(filterProcesses(list, "2", false).map((p) => p.identity.pid)).toEqual([2]);
    expect(filterProcesses(list, "", true).map((p) => p.identity.pid)).toEqual([3, 1, 4]);
  });
});

describe("ProcessTable", () => {
  it("renders only visible rows of a long list", () => {
    const many = Array.from({ length: 2000 }, (_, i) => proc(i + 10, `p${i}`, i * 1024));
    render(<ProcessTable processes={many} sort={{ key: "memory", desc: true }} onSort={() => {}} selected={null} onSelect={() => {}} height={340} />);
    const rows = screen.getAllByRole("row");
    expect(rows.length).toBeLessThan(40);
    expect(screen.getByRole("table").getAttribute("aria-rowcount")).toBe("2001");
  });
  it("sorts via header buttons, exposes aria-sort and selects with the keyboard", () => {
    const onSort = vi.fn();
    const onSelect = vi.fn();
    render(<ProcessTable processes={list} sort={{ key: "memory", desc: true }} onSort={onSort} selected={null} onSelect={onSelect} />);
    expect(screen.getByRole("columnheader", { name: /Memory/ }).getAttribute("aria-sort")).toBe("descending");
    fireEvent.click(screen.getByRole("button", { name: "Sort by Memory" }));
    expect(onSort).toHaveBeenCalledWith({ key: "memory", desc: false });
    fireEvent.click(screen.getByRole("button", { name: "Sort by Name" }));
    expect(onSort).toHaveBeenCalledWith({ key: "name", desc: false });
    const first = screen.getAllByRole("row")[1] as HTMLElement;
    fireEvent.keyDown(first, { key: "ArrowDown" });
    expect(onSelect).toHaveBeenCalledWith(list[1]);
    // Missing values render as an explicit dash, never as zero.
    const gamma = screen.getByText("gamma").closest("[role=row]") as HTMLElement;
    expect(within(gamma).getAllByText("—").length).toBeGreaterThan(0);
    expect(within(gamma).getByText("Denied")).toBeTruthy();
  });
});
