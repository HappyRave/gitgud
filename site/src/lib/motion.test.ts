import { describe, expect, it } from "vitest";
import { currentSection, ease, fade, lerpPoints, morph, progress } from "./motion";

describe("progress", () => {
  it("runs 0 → 1 over the transition length, eased, and stays clamped", () => {
    expect(progress(-20, 600)).toBe(0);
    expect(progress(0, 600)).toBe(0);
    expect(progress(300, 600)).toBeCloseTo(0.5);
    expect(progress(150, 600)).toBeLessThan(0.25);
    expect(progress(600, 600)).toBe(1);
    expect(progress(5000, 600)).toBe(1);
  });

  it("is done at once without a transition", () => {
    expect(progress(0, 0)).toBe(1);
  });

  it("eases symmetrically", () => {
    expect(ease(0.25) + ease(0.75)).toBeCloseTo(1);
  });
});

describe("fade", () => {
  it("maps its window to 0 → 1", () => {
    expect(fade(0.5, 0.6, 0.8)).toBe(0);
    expect(fade(0.7, 0.6, 0.8)).toBeCloseTo(0.5);
    expect(fade(0.9, 0.6, 0.8)).toBe(1);
  });
});

describe("lerpPoints", () => {
  it("moves every point the same share of the way", () => {
    expect(lerpPoints([[0, 0], [10, 100]], [[100, 50], [10, 0]], 0.5)).toEqual([[50, 25], [10, 50]]);
  });
});

describe("currentSection", () => {
  const tops = [0, 800, 1500, 2600];

  it("is the last section whose top passed the reading line", () => {
    expect(currentSection(tops, 100, false)).toBe(0);
    expect(currentSection(tops, 800, false)).toBe(1);
    expect(currentSection(tops, 2000, false)).toBe(2);
  });

  it("is the last one at the bottom of the page, even if its top never reaches the line", () => {
    expect(currentSection(tops, 2000, true)).toBe(3);
  });

  it("is none without sections", () => {
    expect(currentSection([], 0, false)).toBe(-1);
  });
});

describe("morph", () => {
  it("lands the scaled headline exactly on the target", () => {
    const copy: [number, number] = [500, 150], from: [number, number] = [500, 190], to: [number, number] = [370, 90];
    const { k, tx, ty } = morph(copy, from, 76, to, 52);
    expect(k).toBeCloseTo(52 / 76);
    // The headline's top-left after `translate(tx, ty) scale(k)` around the copy's top-left.
    expect(copy[0] + tx + (from[0] - copy[0]) * k).toBeCloseTo(to[0]);
    expect(copy[1] + ty + (from[1] - copy[1]) * k).toBeCloseTo(to[1]);
  });
});
