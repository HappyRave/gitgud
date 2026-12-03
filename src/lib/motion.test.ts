import { describe, expect, it } from "vitest";
import { cubicBezier, foldBack, foldEase, held, Hold } from "./motion";

describe("cubicBezier", () => {
  it("runs from 0 to 1 and matches the linear curve", () => {
    const linear = cubicBezier(0, 0, 1, 1);
    for (const t of [0, 0.25, 0.5, 0.9, 1]) {
      expect(linear(t)).toBeCloseTo(t, 4);
    }
  });

  it("eases out: the fold's curve is ahead of linear and never overshoots", () => {
    expect(foldEase(0)).toBe(0);
    expect(foldEase(1)).toBe(1);
    let last = 0;
    for (let t = 0.05; t < 1; t += 0.05) {
      const v = foldEase(t);
      expect(v).toBeGreaterThan(t);
      expect(v).toBeLessThanOrEqual(1);
      expect(v).toBeGreaterThanOrEqual(last);
      last = v;
    }
  });

  it("foldBack is foldEase played backwards, and matches its CSS curve", () => {
    const css = cubicBezier(0.8, 0, 0.8, 0.3);
    for (let t = 0; t <= 1; t += 0.05) {
      expect(foldBack(t)).toBeCloseTo(1 - foldEase(1 - t), 9);
      expect(foldBack(t)).toBeCloseTo(css(t), 3);
    }
  });
});

describe("held", () => {
  it("folds below the threshold and unfolds only 24 px past it", () => {
    expect(held(false, 599, 600)).toBe(true);
    expect(held(false, 600, 600)).toBe(false);
    expect(held(true, 600, 600)).toBe(true);
    expect(held(true, 623, 600)).toBe(true);
    expect(held(true, 624, 600)).toBe(false);
  });

  it("Hold remembers the last answer", () => {
    const h = new Hold(820);
    expect(h.at(900)).toBe(false);
    expect(h.at(810)).toBe(true);
    expect(h.at(830)).toBe(true);
    expect(h.at(844)).toBe(false);
    expect(h.at(830)).toBe(false);
  });
});
