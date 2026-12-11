import { describe, expect, it } from "vitest";
import { en } from "./en";
import { translate } from "./index";
import { tr } from "./tr";

const placeholders = (s: string) => [...s.matchAll(/\{(\w+)\}/g)].map((m) => m[1]).sort();

describe("i18n", () => {
  it("Turkish has exactly the English keys", () => {
    expect(Object.keys(tr).sort()).toEqual(Object.keys(en).sort());
  });
  it("placeholders match in every translation", () => {
    for (const key of Object.keys(en) as (keyof typeof en)[]) {
      expect(placeholders(tr[key]), key).toEqual(placeholders(en[key]));
    }
  });
  it("interpolates and keeps unknown placeholders visible", () => {
    expect(translate("en", "processes.count", { shown: 1, total: 2 })).toBe("1 of 2 processes");
    expect(translate("tr", "processes.count", { shown: 1, total: 2 })).toBe("2 süreçten 1 tanesi");
    expect(translate("en", "processes.count", { shown: 1 })).toBe("1 of {total} processes");
  });
  it("never calls a growth finding a confirmed leak", () => {
    expect(en["health.growthIntro"]).toMatch(/never a confirmed leak/);
    expect(Object.values(en).some((v) => /confirmed leak/i.test(v) && !/never/i.test(v))).toBe(false);
  });
});
