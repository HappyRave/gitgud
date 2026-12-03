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

  it("hides the hints once the selected tab doesn't fit beside them, and folds against the whole room", () => {
    // Library 80 + selected 100 + chip 40 + add 20 = 240: fits 340 with the 100 px hints, not 339.
    expect(fitTabs(widths(340, 2))).toEqual({ compact: true, folded: ["t0", "t1", "t3", "t4"] });
    expect(fitTabs(widths(339, 2))).toEqual({ compact: true, folded: ["t0", "t1", "t3", "t4"], hidden: true });
    expect(fitTabs(widths(250, 2)).hidden).toBe(true);
  });

  it("hides the hints for a lone tab that only fits without them", () => {
    expect(fitTabs({ ...widths(250, 0, 1) })).toEqual({ compact: true, folded: [], hidden: true });
  });

  it("brings the hints back on a resize only with 24 px to spare", () => {
    const hidden = fitTabs(widths(339, 2));
    expect(fitTabs(widths(350, 2), hidden)).toEqual(hidden);
    expect(fitTabs(widths(364, 2), hidden).hidden).toBeUndefined();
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

  describe("past the fold (R16)", () => {
    // Library 80 + selected 100 (× 20, name 50) + chip 40 (chevron 10) + New tab 20 = 240.
    const tight = (room: number) => ({ ...widths(room, 2), close: 20, chevron: 10, name: 50 });
    const all = ["t0", "t1", "t3", "t4"];

    it("sheds New tab, then the selected tab's ×, then the chip's chevron, never covering the tab", () => {
      expect(fitTabs(tight(240))).toEqual({ compact: true, folded: all, hidden: true });
      expect(fitTabs(tight(239))).toEqual({ compact: true, folded: all, hidden: true, shed: 1 });
      expect(fitTabs(tight(220))).toEqual({ compact: true, folded: all, hidden: true, shed: 1 });
      expect(fitTabs(tight(219))).toEqual({ compact: true, folded: all, hidden: true, shed: 2 });
      expect(fitTabs(tight(199))).toEqual({ compact: true, folded: all, hidden: true, shed: 3 });
      expect(fitTabs(tight(190))).toEqual({ compact: true, folded: all, hidden: true, shed: 3 });
    });

    it("then cuts the selected tab's name to the room, down to MIN_NAME", () => {
      expect(fitTabs(tight(189))).toEqual({ compact: true, folded: all, hidden: true, shed: 3, nameMax: 49 });
      expect(fitTabs(tight(180)).nameMax).toBe(44);
      expect(fitTabs(tight(100)).nameMax).toBe(44);
      // A short name is never cut below its own width.
      expect(fitTabs({ ...tight(100), name: 30 }).nameMax).toBe(30);
    });

    it("gives pieces back on a resize only with 24 px to spare", () => {
      const cut = fitTabs(tight(180));
      // The cut name follows the room up to the whole name, but stays marked until there's slack.
      expect(fitTabs(tight(186), cut)).toEqual({ ...cut, nameMax: 46 });
      expect(fitTabs(tight(200), cut)).toEqual({ ...cut, nameMax: 50 });
      expect(fitTabs(tight(214), cut)).toEqual({ compact: true, folded: all, hidden: true, shed: 3 });
      const noChevron = fitTabs(tight(199));
      expect(fitTabs(tight(223), noChevron)).toEqual(noChevron);
      expect(fitTabs(tight(224), noChevron).shed).toBe(2);
      expect(fitTabs(tight(264), fitTabs(tight(239)))).toEqual({ compact: true, folded: all, hidden: true });
    });

    it("sheds New tab and × for a lone tab, which has no chip", () => {
      const lone = { ...widths(0, 0, 1), close: 20, chevron: 10, name: 50 };
      expect(fitTabs({ ...lone, room: 199 }).shed).toBe(1);
      expect(fitTabs({ ...lone, room: 179 }).shed).toBe(2);
      expect(fitTabs({ ...lone, room: 159 }).nameMax).toBe(49);
    });
  });

  it("counts the gaps between items", () => {
    const w = { ...widths(800), gap: 3 };
    // 7 items, 6 gaps: 600 + 18 + 200 = 818.
    expect(fitTabs({ ...w, room: 818 }).compact).toBe(false);
    expect(fitTabs({ ...w, room: 817 }).compact).toBe(true);
  });
});
