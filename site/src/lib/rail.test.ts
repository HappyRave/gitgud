import { describe, expect, it } from "vitest";
import type { Point } from "./motion";
import { rail } from "./rail";

const at = (n: number, lanes: number[] = []): Point[] => Array.from({ length: n }, (_, i) => [lanes[i] ? 50 : 30, i * 32]);

describe("rail", () => {
  it("joins a straight history with one line per pair of rows", () => {
    const { paths, dots } = rail([{}, {}, {}], at(3), 1);
    expect(paths).toEqual([
      { d: "M30 0 L30 32", lane: 0, dashed: false },
      { d: "M30 32 L30 64", lane: 0, dashed: false },
    ]);
    expect(dots.map((d) => d.head)).toEqual([false, true, false]);
  });

  it("dashes the WIP row's link to the next commit", () => {
    const { paths, dots } = rail([{ wip: true }, {}], at(2), 1);
    expect(paths[0].dashed).toBe(true);
    expect(dots[0].wip).toBe(true);
  });

  it("forks a lane-1 row off the row above and merges it into the row below, main running past it", () => {
    const { paths, dots } = rail([{}, { lane: 1 }, {}], at(3, [0, 1, 0]), 0);
    expect(paths).toEqual([
      { d: "M30 0 C30 16 50 16 50 32", lane: 1, dashed: false },
      { d: "M30 0 L30 64", lane: 0, dashed: false },
      { d: "M50 32 C50 48 30 48 30 64", lane: 1, dashed: false },
    ]);
    expect(dots[1].lane).toBe(1);
  });

  it("has no head when none is given", () => {
    expect(rail([{}, {}], at(2), -1).dots.some((d) => d.head)).toBe(false);
  });
});
