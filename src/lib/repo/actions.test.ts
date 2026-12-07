import { describe, expect, it, vi } from "vitest";
import type { Row } from "$lib/api";
import { LfsFollow } from "$lib/lfs/follow.svelte";
import { Conflicts } from "$lib/merge/conflicts.svelte";
import { OverlapWatch } from "$lib/overlap/watch.svelte";
import { HistoryEdits } from "$lib/plan/edits.svelte";
import { mockCommands } from "$lib/test/ipc";
import { RepoActions } from "./actions.svelte";
import { RepoExtras } from "./extras.svelte";
import { RepoSession } from "./session.svelte";

function makeActions() {
  const session = new RepoSession({ before: () => {}, after: () => {} });
  session.opened = { id: 7, root: "C:/work/game", rows: 10, graphVersion: 1 };
  session.status = {
    root: "C:/work/game",
    head: { kind: "branch", name: "main" },
    entries: [{ path: "Assets/a.cs", index: null, worktree: "modified", kind: "tracked" }],
  };
  const conflicts = new Conflicts(session);
  const extras = new RepoExtras();
  extras.branchData = {
    local: [{ name: "main", current: true, upstream: "origin/main", ahead: 1, behind: 2 }],
    remotes: [],
    fetched: null,
  };
  const edits = new HistoryEdits(session, {
    currentBranch: () => extras.currentBranch,
    closeDetail: () => {},
    focusGraph: () => {},
  });
  const watch = new OverlapWatch();
  const follow = new LfsFollow();
  const actions = new RepoActions({
    session,
    conflicts,
    extras,
    edits,
    watch,
    follow,
    getLayout: () => "drawer",
    getActive: () => true,
    getSuspended: () => false,
    openFind: vi.fn(),
    toggleSidebar: vi.fn(),
    closeDrawerToInspector: vi.fn(),
    isSideOpen: () => false,
    closeSidebar: vi.fn(),
    getShownPane: () => "history",
    setShownPane: vi.fn(),
    revealRow: vi.fn(),
    focusGraph: vi.fn(),
    focusWorking: vi.fn(),
    focusCommit: vi.fn(),
    getRootEl: () => null,
  });
  return { actions, session, extras };
}

const sampleRow = (overrides: Partial<Row> = {}): Row => ({
  id: "1234567890abcdef",
  shortId: "1234567",
  subject: "Add jump",
  author: "Ada",
  time: 1,
  labels: [{ kind: "branch", name: "feat", current: false }],
  wip: false,
  layout: { node: 0, segments: [], overflow: false },
  ...overrides,
});

describe("RepoActions", () => {
  it("computes command enablement and palette context from repo state", () => {
    const { actions } = makeActions();
    expect(actions.can).toMatchObject({
      fetch: true,
      pull: true,
      push: true,
      stash: true,
      undo: true,
      redo: true,
      newBranch: true,
      find: true,
      sidebar: true,
    });

    const palette = actions.getPaletteContext();
    expect(palette).not.toBeNull();
    expect(palette?.repoId).toBe(7);
    expect(palette?.repoName).toBe("game");
    expect(palette?.actions.onsidebar).toBeDefined();
    expect(palette?.actions.branches).toHaveLength(1);
  });

  it("builds commitActions, mergeItems, and graph menuItems consistently", () => {
    const { actions } = makeActions();
    const row = sampleRow();
    const { create, apply } = actions.commitActions(row);
    expect(create.map((m) => m.label)).toEqual(["New branch here…", "New tag here…"]);
    expect(apply.map((m) => m.label)).toEqual(["Cherry-pick…", "Revert commit…", "Reset main to here…"]);

    expect(actions.mergeItems(row).map((m) => m.label)).toEqual(["Merge feat into main…"]);

    const labels = actions.menuItems(row, 10, 20).map((m) => m.label);
    expect(labels).toContain("Merge feat into main…");
    expect(labels).toContain("Compare with main");
    expect(labels).toContain("Compare with working copy");

    actions.mergeItems(row)[0].run();
    expect(actions.ask).toEqual({ kind: "merge", rev: "feat", label: "feat" });
  });

  it("startFetch uses presentRefs (no repo_state) and bumps overlapBump", async () => {
    const calls = mockCommands({
      fetch: () => ({ id: 7, root: "C:/work/game", rows: 11, graphVersion: 2 }),
    });
    const { actions, session, extras } = makeActions();
    const ok = await actions.startFetch();
    expect(ok).toBe(true);
    expect(calls.map((c) => c.cmd)).toEqual(["fetch"]);
    expect(session.opened?.graphVersion).toBe(2);
    expect(extras.overlapBump).toBe(1);
    expect(session.notice).toBe("Fetched");
  });

  it("startPush unlocks multiple LFS paths in parallel with progress and uses presentRefs", async () => {
    const calls = mockCommands({
      push: () => ({ id: 7, root: "C:/work/game", rows: 10, graphVersion: 2 }),
      lfs_unlock: () => null,
    });
    const { actions, session, extras } = makeActions();
    const ok = await actions.startPush({
      remote: "origin",
      branch: "main",
      remoteBranch: "main",
      setUpstream: false,
      forceWithLease: false,
      unlockPaths: ["Assets/a.png", "Assets/b.png"],
    });
    expect(ok).toBe(true);
    expect(calls.map((c) => c.cmd)).toEqual(["push", "lfs_unlock", "lfs_unlock"]);
    expect(calls.filter((c) => c.cmd === "repo_state")).toHaveLength(0);
    expect(session.opened?.graphVersion).toBe(2);
    expect(extras.overlapBump).toBe(1);
    expect(session.notice).toBe("Pushed main to origin/main");
  });
});
