import { describe, expect, it } from "vitest";
import { flatten, parsePath, pathText } from "$lib/iconPath";

describe("parsePath", () => {
  it("reads absolute and relative commands into absolute subpaths", () => {
    const [a, b] = parsePath("M1 2H5V6L1 6ZM2 2h3v1l-3 0");
    expect(a.start).toEqual([1, 2]);
    expect(a.segs.map((s) => s.to)).toEqual([
      [5, 2],
      [5, 6],
      [1, 6],
    ]);
    expect(a.closed).toBe(true);
    expect(b.segs.map((s) => s.to)).toEqual([
      [5, 2],
      [5, 3],
      [2, 3],
    ]);
    expect(b.closed).toBe(false);
  });

  it("reads arcs and curves", () => {
    const [s] = parsePath("M0 0A2 2 0 0 1 4 0C4 2 0 2 0 4");
    expect(s.segs[0]).toEqual({ t: "A", rx: 2, ry: 2, rot: 0, large: 0, sweep: 1, to: [4, 0] });
    expect(s.segs[1]).toEqual({ t: "C", c1: [4, 2], c2: [0, 2], to: [0, 4] });
  });

  it("treats numbers after M as line-tos", () => {
    const [s] = parsePath("M0 0 1 1 2 0");
    expect(s.segs.map((x) => x.to)).toEqual([
      [1, 1],
      [2, 0],
    ]);
  });

  it("fails loudly on a command it doesn't know", () => {
    expect(() => parsePath("M0 0Q1 1 2 2")).toThrow(/unsupported command "Q"/);
  });
});

describe("pathText", () => {
  it("writes subpaths back as absolute path data", () => {
    expect(pathText(parsePath("M1 2h3v1ZM0 0A2 2 0 0 1 4 0C4 2 0 2 0 4"))).toBe("M1 2L4 2L4 3ZM0 0A2 2 0 0 1 4 0C4 2 0 2 0 4");
  });
});

describe("flatten", () => {
  it("keeps lines as they are and drops a closing point equal to the start", () => {
    expect(flatten(parsePath("M0 0L2 0L2 2L0 0Z")[0])).toEqual({
      pts: [
        [0, 0],
        [2, 0],
        [2, 2],
      ],
      closed: true,
    });
  });

  it("puts an arc's points on its circle, ending exactly at its end", () => {
    const { pts } = flatten(parsePath("M0 0A2 2 0 0 1 4 0")[0]);
    for (const [x, y] of pts) {
      expect(Math.hypot(x - 2, y)).toBeCloseTo(2, 9);
    }
    expect(pts[pts.length - 1]).toEqual([4, 0]);
    // Sweep 1 runs clockwise on screen: through the top (y < 0).
    expect(Math.min(...pts.map((p) => p[1]))).toBeCloseTo(-2, 1);
  });

  it("refuses a rotated arc", () => {
    expect(() => flatten(parsePath("M0 0A2 1 30 0 1 4 0")[0])).toThrow(/rotated/);
  });
});
