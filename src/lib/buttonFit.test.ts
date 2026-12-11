import { describe, expect, it } from "vitest";
import { fitBox } from "./buttonFit";
import type { TextLine } from "./textLine";

const SCALES = [1, 1.25, 1.5, 1.75, 2, 2.25, 2.5, 3];
// Line boxes as textLine measures them at 1×, with the capitals' rows at each scale made up of both parities.
const lines = (scale: number): TextLine[] =>
  [8, 9].flatMap((cap1x) => {
    const capRows = Math.round(cap1x * scale) + (cap1x === 9 ? 1 : 0);
    const height = Math.round(17 * scale) / scale;
    return [{ height, baseline: Math.round(13 * scale) / scale, capRows, capMid: capRows / 2 }];
  });

/** Where a box's line lands (CSS px from its top) with the fit's padding: centred in the content box, or under the top padding. */
function lineTop(height: number, padTop: number, padBottom: number, line: TextLine, centred: boolean, border = 0): number {
  return centred ? padTop + (height - padTop - padBottom - line.height) / 2 : border + padTop;
}

describe("fitBox", () => {
  for (const scale of SCALES) {
    for (const line of lines(scale)) {
      for (const nominal of [18, 20, 22, 24, 26]) {
        for (const centred of [true, false]) {
          // A line set from the top needs room above it in the box.
          if (!centred && nominal < line.height + 3) {
            continue;
          }
          it(`centres the capitals of ${line.capRows} rows in a ${nominal} px box at ${scale}× (${centred ? "centred" : "top"})`, () => {
            const fit = fitBox(nominal, line, scale, { centred, border: centred ? 0 : 1 / scale });
            const drawn = fit.height * scale;
            expect(drawn).toBeCloseTo(Math.round(drawn), 6);
            expect((Math.round(drawn) - line.capRows) % 2).toBe(0);
            expect((fit.height + fit.marginBottom) * scale).toBeCloseTo(Math.round(nominal * scale), 6);
            const top = lineTop(fit.height, fit.padTop, fit.padBottom, line, centred, 1 / scale);
            const capCentre = (top + line.baseline) * scale - line.capMid;
            expect(capCentre).toBeCloseTo(drawn / 2, 6);
            expect(fit.padTop).toBeGreaterThan(-1e-9);
            expect(fit.padBottom).toBeGreaterThan(-1e-9);
          });
        }
      }
    }
  }

  it("keeps a tile's height and puts its capitals at most half a pixel high", () => {
    for (const scale of SCALES) {
      for (const line of lines(scale)) {
        const fit = fitBox(22, line, scale, { tile: true });
        expect(fit.height * scale).toBeCloseTo(Math.round(22 * scale), 6);
        expect(fit.marginBottom).toBe(0);
        const top = lineTop(fit.height, fit.padTop, fit.padBottom, line, true);
        const off = (top + line.baseline) * scale - line.capMid - (fit.height * scale) / 2;
        expect([0, -0.5]).toContainEqual(Math.round(off * 2) / 2);
      }
    }
  });

  it("shrinks a box one device pixel when its height and the capitals' differ in parity", () => {
    const line = { height: 17, baseline: 13, capRows: 9, capMid: 4.5 };
    expect(fitBox(24, line, 1).height).toBe(23);
    expect(fitBox(24, line, 1).marginBottom).toBe(1);
    expect(fitBox(23, line, 1).height).toBe(23);
  });

  it("says so when a line set from the top can't fit the box", () => {
    const errors: unknown[] = [];
    const original = console.error;
    console.error = (...args: unknown[]) => errors.push(args);
    try {
      fitBox(16, { height: 17, baseline: 13, capRows: 9, capMid: 4.5 }, 1, { centred: false, border: 1 });
    } finally {
      console.error = original;
    }
    expect(errors).toHaveLength(1);
  });
});
