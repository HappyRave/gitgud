import { describe, expect, it } from "vitest";
import type { Branches } from "$lib/api";
import { pickRows } from "./pickBranch";

const local = (name: string, upstream: string | null = null, current = false) => ({ name, current, upstream, ahead: 0, behind: 0 });
const branches: Branches = {
  local: [local("feature/max/hand-menu", "origin/feature/max/hand-menu"), local("main", "origin/main", true)],
  remotes: [
    { name: "origin", branches: ["origin/feature/max/hand-menu", "origin/feature/sarah/Hand-menu", "origin/main"] },
    { name: "fork", branches: ["fork/main"] },
  ],
  fetched: null,
};

describe("pickRows", () => {
  it("lists local branches first, then what only a remote has, never the current one", () => {
    const { rows, total } = pickRows(branches, " ");
    expect(total).toBe(3);
    expect(rows).toEqual([
      { group: "Local", label: "feature/max/hand-menu", ref: "refs/heads/feature/max/hand-menu", remote: null },
      { group: "On origin", label: "feature/sarah/Hand-menu", ref: "refs/remotes/origin/feature/sarah/Hand-menu", remote: "origin/feature/sarah/Hand-menu" },
      { group: "On fork", label: "main", ref: "refs/remotes/fork/main", remote: "fork/main" },
    ]);
  });

  it("keeps the names that hold every word, in any order and case", () => {
    const { rows, total, words } = pickRows(branches, "Hand sarah");
    expect(rows.map((r) => r.label)).toEqual(["feature/sarah/Hand-menu"]);
    expect([total, words]).toEqual([3, ["hand", "sarah"]]);
  });
});
