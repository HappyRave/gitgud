import { describe, expect, it } from "vitest";
import { pushTo, sameData, toggleSet, toggledSet } from "./util";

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

describe("sets helpers", () => {
  it("toggleSet adds missing values and removes existing ones in place", () => {
    const set = new Set<string>(["a"]);
    expect(toggleSet(set, "b")).toBe(true);
    expect([...set]).toEqual(["a", "b"]);
    expect(toggleSet(set, "a")).toBe(false);
    expect([...set]).toEqual(["b"]);
  });

  it("toggledSet returns a new Set without mutating the original", () => {
    const original = new Set(["x"]);
    const added = toggledSet(original, "y");
    const removed = toggledSet(added, "x");
    expect([...original]).toEqual(["x"]);
    expect([...added]).toEqual(["x", "y"]);
    expect([...removed]).toEqual(["y"]);
  });
});

describe("pushTo", () => {
  it("appends values under a key, creating the array on first insert", () => {
    const map = new Map<string, number[]>();
    pushTo(map, "a", 1);
    pushTo(map, "a", 2);
    pushTo(map, "b", 3);
    expect([...map.entries()]).toEqual([
      ["a", [1, 2]],
      ["b", [3]],
    ]);
  });
});
