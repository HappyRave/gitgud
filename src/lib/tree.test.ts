import { describe, expect, it } from "vitest";
import { byName, flattenTree } from "./tree";

interface N {
  name: string;
  kids?: N[];
}

const tree: N[] = [
  { name: "a", kids: [{ name: "a1" }, { name: "a2", kids: [{ name: "a2x" }] }] },
  { name: "b" },
];

describe("flattenTree", () => {
  it("walks depth-first and skips the inside of closed nodes", () => {
    const rows = flattenTree(tree, (n) => n.kids, (n) => n.name !== "a2");
    expect(rows.map((r) => `${r.depth}:${r.node.name}`)).toEqual(["0:a", "1:a1", "1:a2", "0:b"]);
  });

  it("lists only the roots when nothing is open", () => {
    expect(flattenTree(tree, (n) => n.kids, () => false).map((r) => r.node.name)).toEqual(["a", "b"]);
  });
});

describe("byName", () => {
  it("sorts like localeCompare", () => {
    const names = ["b", "A", "a", "Z", "10", "2"];
    expect([...names].sort(byName)).toEqual([...names].sort((x, y) => x.localeCompare(y)));
  });
});
