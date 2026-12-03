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

  it("unfolds on a resize only once there are 24 px to spare", () => {
    const folded = fitTabs(widths(699));
    expect(fitTabs(widths(700), folded)).toEqual(folded);
    expect(fitTabs(widths(723), folded)).toEqual(folded);
    expect(fitTabs(widths(724), folded)).toEqual({ compact: true, folded: [] });
    // Back to the words, with the same slack.
    expect(fitTabs(widths(823), { compact: true, folded: [] })).toEqual({ compact: true, folded: [] });
    expect(fitTabs(widths(824), { compact: true, folded: [] })).toEqual({ compact: false, folded: [] });
  });

  it("folds at once on a resize, whatever came before", () => {
    expect(fitTabs(widths(540), { compact: true, folded: ["t4"] })).toEqual({ compact: true, folded: ["t3", "t4"] });
  });

  it("steps back one level at a time when the slack allows only some", () => {
    // Two folded at 540. At 660 a third tab fits, but not at 636: nothing moves. At 670 it fits
    // with 24 px to spare, the fourth doesn't even then: one comes back.
    const two = fitTabs(widths(540));
    expect(fitTabs(widths(660), two)).toEqual(two);
    expect(fitTabs(widths(670), two)).toEqual({ compact: true, folded: ["t4"] });
  });

  it("counts the gaps between items", () => {
    const w = { ...widths(800), gap: 3 };
    // 7 items, 6 gaps: 600 + 18 + 200 = 818.
    expect(fitTabs({ ...w, room: 818 }).compact).toBe(false);
    expect(fitTabs({ ...w, room: 817 }).compact).toBe(true);
  });
});
