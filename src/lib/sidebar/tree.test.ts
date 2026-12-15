import { describe, expect, it } from "vitest";
import type { Branch } from "$lib/api";
import { aheadBehind, branchTree, remoteTreeRows, visibleRows, type Node, type RemoteRow } from "./tree";

const b = (name: string, extra: Partial<Branch> = {}): Branch => ({
  name,
  current: false,
  upstream: null,
  ahead: 0,
  behind: 0,
  ...extra,
});

const labels = (rows: { node: Node; depth: number }[]) =>
  rows.map(({ node, depth }) => "  ".repeat(depth) + (node.kind === "folder" ? `${node.name}/` : node.name));

describe("branchTree", () => {
  it("groups by folder, plain branches before folders, each sorted", () => {
    const tree = branchTree([b("feature/stack"), b("master"), b("conflict/theirs"), b("conflict/ours"), b("hotfix/x"), b("dev")]);

    expect(labels(visibleRows(tree, new Set()))).toEqual([
      "dev",
      "master",
      "conflict/",
      "  ours",
      "  theirs",
      "feature/",
      "  stack",
      "hotfix/",
      "  x",
    ]);
  });

  it("nests deeper folders", () => {
    const tree = branchTree([b("feature/ui/theme"), b("feature/login")]);

    expect(labels(visibleRows(tree, new Set()))).toEqual(["feature/", "  login", "  ui/", "    theme"]);
  });

  it("keeps each leaf's branch data", () => {
    const main = b("main", { current: true });
    const [leaf] = branchTree([main]);
    expect(leaf).toEqual({ kind: "branch", name: "main", branch: main });
  });
});

describe("visibleRows", () => {
  it("hides what is inside a collapsed folder", () => {
    const tree = branchTree([b("feature/a"), b("feature/ui/b"), b("main")]);

    expect(labels(visibleRows(tree, new Set(["feature/"])))).toEqual(["main", "feature/"]);
    expect(labels(visibleRows(tree, new Set(["feature/ui/"])))).toEqual(["main", "feature/", "  a", "  ui/"]);
  });
});

describe("remoteTreeRows", () => {
  const drawn = (rows: RemoteRow[]) =>
    rows.map((r) => (r.kind === "remote" ? `${r.remote} ${r.count}` : "  ".repeat(r.depth) + (r.kind === "folder" ? `${r.name}/ ${r.count}` : r.label)));
  const origin = { name: "origin", branches: ["origin/main", "origin/feature/ui/theme", "origin/feature/login"] };

  it("lists an open remote's branches in folders with their counts", () => {
    expect(drawn(remoteTreeRows([origin], new Set(), new Set()))).toEqual(["origin 3"]);

    const rows = remoteTreeRows([origin], new Set(["origin"]), new Set());
    expect(drawn(rows)).toEqual(["origin 3", "  main", "  feature/ 2", "    login", "    ui/ 1", "      theme"]);
    expect(rows.flatMap((r) => (r.kind === "branch" ? [r.name] : []))).toEqual(["origin/main", "origin/feature/login", "origin/feature/ui/theme"]);

    const feature = rows.find((r) => r.kind === "folder")!.key;
    expect(drawn(remoteTreeRows([origin], new Set(["origin"]), new Set([feature])))).toEqual(["origin 3", "  main", "  feature/ 2"]);
  });

  it("starts a big remote with its folders folded", () => {
    const big = { name: "origin", branches: Array.from({ length: 40 }, (_, i) => `origin/feature/${i % 2 ? "max" : "sarah"}/${i}`) };
    const rows = remoteTreeRows([big], new Set(["origin"]), new Set());
    expect(drawn(rows)).toEqual(["origin 40", "  feature/ 40"]);
    expect(drawn(remoteTreeRows([big], new Set(["origin"]), new Set([rows[1].key])))).toEqual(["origin 40", "  feature/ 40", "    max/ 20", "    sarah/ 20"]);
  });
});

describe("aheadBehind", () => {
  it("shows only what is non-zero", () => {
    expect(aheadBehind(b("x", { ahead: 2, behind: 1 }))).toBe("↑2 ↓1");
    expect(aheadBehind(b("x", { ahead: 3 }))).toBe("↑3");
    expect(aheadBehind(b("x", { behind: 4 }))).toBe("↓4");
    expect(aheadBehind(b("x"))).toBe("");
  });
});
