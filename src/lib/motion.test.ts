import { describe, expect, it } from "vitest";
import { cubicBezier, foldEase } from "./motion";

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
});
