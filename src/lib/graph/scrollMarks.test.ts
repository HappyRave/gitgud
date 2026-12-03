import { describe, expect, it } from "vitest";
import { scrollMarks } from "./scrollMarks";

describe("scrollMarks", () => {
  it("spreads rows over the track, first at the top and last at the bottom", () => {
    expect(scrollMarks([0, 50, 100], 101, 202, 2)).toEqual([0, 100, 200]);
  });

  it("keeps hits on the same pixel once, in order", () => {
    expect(scrollMarks([9001, 3, 9000, 2], 10_000, 102, 2)).toEqual([0, 90]);
  });

  it("draws nothing without rows or room", () => {
    expect(scrollMarks([1], 0, 100, 2)).toEqual([]);
    expect(scrollMarks([1], 10, 2, 2)).toEqual([]);
  });
});
