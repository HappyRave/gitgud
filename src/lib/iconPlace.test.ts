import { describe, expect, it } from "vitest";
import { CENTRED, dropToBaseline, fitForText } from "$lib/iconPlace";
import { ICONS, type IconDef } from "$lib/icons";

const SCALES = [1, 1.25, 1.5, 1.75, 2];

describe("fitForText", () => {
  it("centres a symmetric icon on capitals of either parity", () => {
    for (const capRows of [8, 9]) {
      expect(fitForText("add", ICONS.add, 1, capRows).miss).toBe(0);
    }
  });

  it("centres circles by changing their diameter", () => {
    for (const name of ["dot", "clock", "commit"] as const) {
      expect(fitForText(name, ICONS[name], 1, 8).miss).toBe(0);
    }
  });

  it("leaves a lone horizontal line of the wrong parity half a pixel off, at its weight", () => {
    const p = fitForText("remove", ICONS.remove, 1, 8);
    expect(p.miss).toBe(0.5);
    expect(p.icon.stroke).toBe(1);
    expect(fitForText("remove", ICONS.remove, 1, 9).miss).toBe(0);
  });

  // Even bars are worth more than half a pixel: three of them have an odd ink height, like a lone line.
  it("centres every other icon at every scale but the warning triangle's tip and evenly barred ones", () => {
    const off = new Set<string>();
    for (const [name, def] of Object.entries(ICONS) as [string, IconDef][]) {
      for (const scale of SCALES) {
        for (const capRows of [8, 9, 11, 13, 15, 17]) {
          if (fitForText(name, def, scale, capRows).miss > CENTRED) {
            off.add(name);
          }
        }
      }
    }
    expect([...off].sort()).toEqual(["list", "minimize", "remove", "tree", "warning"]);
  });
});

describe("dropToBaseline", () => {
  it("puts the ink centre on the capitals' centre, in whole device rows", () => {
    for (const [capRows, capMid] of [
      [9, 4.5],
      [8, 4],
    ]) {
      const p = fitForText("pull", ICONS.pull, 1, capRows);
      const drop = dropToBaseline(p, capMid);
      expect(Number.isInteger(drop)).toBe(true);
      // Ink centre, measured up from the baseline, against the capitals' centre.
      expect(Math.abs(drop - (p.ink.top + p.ink.bottom) / 2 - capMid)).toBeCloseTo(p.miss, 9);
    }
  });
});
