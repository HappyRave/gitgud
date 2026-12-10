import { describe, expect, it } from "vitest";
import { outline } from "$lib/iconOutline";
import { flatten, parsePath, type Pt } from "$lib/iconPath";

/** Signed area of each polygon in path data (screen coordinates). */
const areas = (d: string) =>
  parsePath(d)
    .map(flatten)
    .map(({ pts }) => pts.reduce((sum, [x, y], i) => sum + (x * pts[(i + 1) % pts.length][1] - pts[(i + 1) % pts.length][0] * y) / 2, 0));

const box = (d: string) => {
  const pts: Pt[] = parsePath(d).flatMap((s) => flatten(s).pts);
  const xs = pts.map((p) => p[0]);
  const ys = pts.map((p) => p[1]);
  return [Math.min(...xs), Math.min(...ys), Math.max(...xs), Math.max(...ys)].map((v) => Math.round(v * 1000) / 1000);
};

describe("outline", () => {
  it("draws a line as a band with a disc at each end", () => {
    const d = outline(parsePath("M2 5L8 5"), 2);
    expect(d.startsWith("M2 6L8 6L8 4L2 4Z")).toBe(true);
    expect(areas(d)).toHaveLength(3);
    expect(box(d)).toEqual([1, 4, 9, 6]);
  });

  it("puts a disc on every corner of a closed shape", () => {
    const d = outline(parsePath("M1 1H5V5H1Z"), 1);
    expect(areas(d)).toHaveLength(8);
    expect(box(d)).toEqual([0.5, 0.5, 5.5, 5.5]);
  });

  it("winds every polygon the same way, so a non-zero fill unites them", () => {
    const d = outline(parsePath("M1 1L5 5L9 1M2 8A3 3 0 0 1 8 8"), 1);
    expect([...new Set(areas(d).map(Math.sign))]).toEqual([-1]);
  });

  it("bends one band along an arc, its ends square to the arc", () => {
    const d = outline(parsePath("M2 8A3 3 0 0 1 8 8"), 1);
    const [arcBand] = parsePath(d).map(flatten);
    const xs = arcBand.pts.map((p) => p[0]);
    expect([Math.min(...xs), Math.max(...xs)]).toEqual([1.5, 8.5]);
    expect(box(d)).toEqual([1.5, 4.5, 8.5, 8.5]);
  });

  it("draws a lone point as a disc", () => {
    expect(areas(outline(parsePath("M3 3L3 3"), 2))).toHaveLength(1);
  });
});
