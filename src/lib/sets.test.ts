import { describe, expect, it } from "vitest";
import { toggleSet, toggledSet } from "./sets";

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
