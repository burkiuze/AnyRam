import { describe, expect, it } from "vitest";
import { ageSecs, formatBytes, formatBytesTick, formatDuration, formatPercent, formatRate, NA, ratio } from "./format";

describe("format", () => {
  it("formats bytes with IEC units and explicit missing values", () => {
    expect(formatBytes(0)).toBe("0 B");
    expect(formatBytes(1023)).toBe("1023 B");
    expect(formatBytes(1024)).toBe("1.0 KiB");
    expect(formatBytes(1.5 * 1024 ** 3)).toBe("1.5 GiB");
    expect(formatBytes(-2048)).toBe("−2.0 KiB");
    expect(formatBytes(null)).toBe(NA);
    expect(formatBytes(Number.NaN)).toBe(NA);
    expect(formatBytes(2 ** 60)).toBe("1024.0 PiB");
  });
  it("formats axis ticks without duplicate labels", () => {
    const g = 1024 ** 3;
    expect(formatBytesTick(1.5 * g)).toBe("1.5 GiB");
    expect(formatBytesTick(2 * g)).toBe("2 GiB");
    expect(formatBytesTick(0)).toBe("0 B");
  });
  it("formats rates, percents, durations and ratios", () => {
    expect(formatRate((1024 ** 2) / 60)).toBe("+1.00 MiB/min");
    expect(formatRate(0)).toBe("0.00 MiB/min");
    expect(formatRate(null)).toBe(NA);
    expect(formatPercent(12.345)).toBe("12.3%");
    expect(formatDuration(59)).toBe("59s");
    expect(formatDuration(3725)).toBe("1h 2m");
    expect(formatDuration(-1)).toBe(NA);
    expect(ratio(5, 10)).toBe(0.5);
    expect(ratio(5, 0)).toBeNull();
    expect(ratio(null, 10)).toBeNull();
    expect(ratio(20, 10)).toBe(1);
  });
  it("computes ages", () => {
    expect(ageSecs("2026-01-01T00:00:10Z", Date.parse("2026-01-01T00:00:20Z"))).toBe(10);
    expect(ageSecs(null)).toBeNull();
    expect(ageSecs("garbage")).toBeNull();
  });
});
