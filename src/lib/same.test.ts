import { describe, expect, it } from "vitest";
import { sameData } from "./same";

describe("sameData", () => {
  it("compares nested data by value", () => {
    const diff = () => ({ path: "a.cs", binary: false, hunks: [{ lines: [{ kind: "added", old: null, text: "x" }] }] });
    expect(sameData(diff(), diff())).toBe(true);
    const other = diff();
    other.hunks[0].lines[0].text = "y";
    expect(sameData(diff(), other)).toBe(false);
  });

  it("tells missing keys, nulls, lengths and lists apart", () => {
    expect(sameData({ a: undefined }, { b: undefined })).toBe(false);
    expect(sameData(null, {})).toBe(false);
    expect(sameData([1], [1, 2])).toBe(false);
    expect(sameData([], {})).toBe(false);
  });
});
