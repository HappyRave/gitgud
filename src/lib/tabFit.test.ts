import { describe, expect, it } from "vitest";
import { fitTabs, type TabWidths } from "./tabFit";

const widths = (room: number, selected = 0, count = 5): TabWidths => ({
  room,
  hintsWide: 200,
  hintsCompact: 100,
  library: 80,
  add: 20,
  chip: 40,
  gap: 0,
  tabs: Array.from({ length: count }, (_, i) => ({ key: `t${i}`, width: 100, selected: i === selected })),
});

describe("fitTabs", () => {
  it("keeps the hints' words while every tab fits", () => {
    expect(fitTabs(widths(600 + 200))).toEqual({ compact: false, folded: [] });
  });

  it("turns the hints to icons before folding any tab", () => {
    expect(fitTabs(widths(799))).toEqual({ compact: true, folded: [] });
    expect(fitTabs(widths(700))).toEqual({ compact: true, folded: [] });
  });

  it("folds the last tabs whole, never shrinking one", () => {
    // 100 hints + 80 library + 40 chip + 20 add leaves 459 px: four tabs.
    expect(fitTabs(widths(699))).toEqual({ compact: true, folded: ["t4"] });
    expect(fitTabs(widths(540))).toEqual({ compact: true, folded: ["t3", "t4"] });
  });

  it("always keeps the selected tab, and folds in order after the first that doesn't fit", () => {
    expect(fitTabs(widths(540, 4))).toEqual({ compact: true, folded: ["t2", "t3"] });
    const fit = fitTabs({ ...widths(540, 4), tabs: widths(540, 4).tabs.map((t) => (t.key === "t1" ? { ...t, width: 300 } : t)) });
    expect(fit.folded).toEqual(["t1", "t2", "t3"]);
  });

  it("folds every other tab when only the selected one fits", () => {
    expect(fitTabs(widths(250, 2)).folded).toEqual(["t0", "t1", "t3", "t4"]);
  });

  it("counts the gaps between items", () => {
    const w = { ...widths(800), gap: 3 };
    // 7 items, 6 gaps: 600 + 18 + 200 = 818.
    expect(fitTabs({ ...w, room: 818 }).compact).toBe(false);
    expect(fitTabs({ ...w, room: 817 }).compact).toBe(true);
  });
});
