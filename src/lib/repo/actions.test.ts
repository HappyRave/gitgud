import { describe, expect, it, vi } from "vitest";
import type { Row } from "$lib/api";
import { LfsFollow } from "$lib/lfs/follow.svelte";
import { Conflicts } from "$lib/merge/conflicts.svelte";
import { OverlapWatch } from "$lib/overlap/watch.svelte";
import { HistoryEdits } from "$lib/plan/edits.svelte";
import { mockCommands } from "$lib/test/ipc";
import { LANDED_MS, RepoActions } from "./actions.svelte";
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
  return { actions, session, extras, edits };
}

const sampleRow = (overrides: Partial<Row> = {}): Row => ({
  id: "1234567890abcdef",
  shortId: "1234567",
  subject: "Add jump",
  author: "Ada",
  time: 1,
  labels: [{ kind: "branch", name: "feat", current: false }],
  wip: false,
  place: "elsewhere",
  parentPlace: "elsewhere",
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
      switchBranch: true,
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

  it("doesn't ask what the scenes miss while a download brings it", async () => {
    const check = vi.fn(() => ({ partial: false, toDownload: { files: 0, bytes: 0 }, offers: [], newPacks: [], askAbove: 1 }));
    mockCommands({ lfs_follow_check: check });
    const { actions, session } = makeActions();
    let done = () => {};
    const net = session.network("lfs", () => new Promise((ok) => (done = () => ok(null))));

    expect(actions.checkLfsFollow(7)).toBeUndefined();
    expect(check).not.toHaveBeenCalled();

    done();
    await net;
    actions.checkLfsFollow(7);
    await vi.waitFor(() => expect(check).toHaveBeenCalledOnce());
  });

  it("builds commitActions, mergeItems, and graph menuItems consistently", () => {
    const { actions } = makeActions();
    const row = sampleRow();
    const { create, apply } = actions.commitActions(row);
    expect(create.map((m) => m.label)).toEqual(["New branch here…", "New tag here…"]);
    expect(apply.map((m) => m.label)).toEqual(["Cherry-pick…", "Revert…", "Reset main to here…"]);

    expect(actions.mergeItems(row).map((m) => m.label)).toEqual(["Merge feat into main…"]);

    const items = actions.menuItems(row, 10, 20);
    expect(items.filter((m) => m.group)).toHaveLength(4);
    const labels = items.map((m) => m.label);
    expect(labels).toContain("Merge feat into main…");
    expect(labels).toContain("Compare with main");
    expect(labels).toContain("Compare with working copy");

    actions.mergeItems(row)[0].run?.();
    expect(actions.ask).toEqual({ kind: "merge", rev: "feat", label: "feat" });
  });

  it("offers to stash and switch when edits stand in the way, to the branch that was asked for", async () => {
    const { actions, session } = makeActions();
    const stashed = vi.fn();
    mockCommands({
      checkout: () => {
        throw "error: Your local changes to the following files would be overwritten by checkout:\n\tAssets/a.cs\n\tAssets/b.cs\nAborting";
      },
      stash_and_checkout: ({ option }) => {
        stashed(option);
        return session.opened!;
      },
      repo_state: () => ({ status: session.status!, merge: null, rebase: null, sequencer: null, undo: null, redo: null }),
    });

    actions.guardedCheckout("feat/jump");
    await vi.waitFor(() => expect(actions.heldSwitch).not.toBeNull());
    expect(actions.heldSwitch).toMatchObject({
      title: "Can't switch to feat/jump yet",
      text: "your edits to a.cs and 1 other file would be overwritten",
    });

    actions.heldSwitch!.actions.find((a) => a.label === "Stash and switch")!.run();
    await vi.waitFor(() => expect(session.notice).toContain("switched to feat/jump"));
    expect(stashed).toHaveBeenCalledWith({ kind: "switch", branch: "feat/jump" });
    expect(session.error).toBeNull();
    expect(actions.heldSwitch).toBeNull();
  });

  it("says why a commit's entries can't run", () => {
    const { actions, session } = makeActions();
    const why = (row: Row) => Object.fromEntries(actions.menuItems(row, 0, 0).flatMap((m) => (m.why ? [[m.label, m.why]] : [])));

    expect(why(sampleRow({ labels: [], place: "first" }))).toEqual({
      "Reword…": "first commit",
      "Fixup into parent": "first commit",
      Drop: "first commit",
      "Edit history from here…": "first commit",
      "Merge into main…": "already in main",
    });

    session.sequencer = { kind: "revert", commit: "c", shortId: "c", subject: "s", message: "", conflicts: [] };
    expect(why(sampleRow())).toMatchObject({ "Check out": "a revert is in progress", "Cherry-pick…": "a revert is in progress" });
  });

  it("keeps each staged / unstaged file pending until its write lands, then settles it; a later click on a file keeps it pending", async () => {
    vi.useFakeTimers();
    try {
      const writes: (() => void)[] = [];
      const opened = { id: 7, root: "C:/work/game", rows: 10, graphVersion: 1 };
      const held = () => new Promise<typeof opened>((resolve) => writes.push(() => resolve(opened)));
      mockCommands({
        stage: held,
        unstage: held,
        repo_state: () => ({
          status: { root: "C:/work/game", head: { kind: "branch", name: "main" }, entries: [] },
          merge: null,
          rebase: null,
          sequencer: null,
          undo: null,
          redo: null,
        }),
      });
      const { actions } = makeActions();

      actions.stage(["a.cs", "b.cs"]);
      actions.unstage(["b.cs"]);
      expect(Object.fromEntries(actions.pending)).toEqual({ "a.cs": { staged: true }, "b.cs": { staged: false } });

      await vi.waitFor(() => expect(writes).toHaveLength(1));
      writes[0]();
      await vi.waitFor(() => expect(actions.pending.has("a.cs")).toBe(false));
      expect([...actions.landed]).toEqual(["a.cs"]);
      expect(actions.pending.get("b.cs")).toEqual({ staged: false });

      await vi.waitFor(() => expect(writes).toHaveLength(2));
      writes[1]();
      await vi.waitFor(() => expect(actions.pending.size).toBe(0));
      expect([...actions.landed].sort()).toEqual(["a.cs", "b.cs"]);
      vi.advanceTimersByTime(LANDED_MS);
      expect(actions.landed.size).toBe(0);
    } finally {
      vi.useRealTimers();
    }
  });

  it("puts a file back as it was when its stage fails, without settling it", async () => {
    mockCommands({
      stage: () => {
        throw new Error("index.lock exists");
      },
    });
    const { actions, session } = makeActions();

    actions.stage(["a.cs"]);
    expect(actions.pending.has("a.cs")).toBe(true);
    await vi.waitFor(() => expect(actions.pending.size).toBe(0));
    expect(actions.landed.size).toBe(0);
    expect(session.error).toContain("index.lock exists");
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

  it("a push of the rewritten branch takes the Done panel's force-push offer away", async () => {
    mockCommands({ push: () => ({ id: 7, root: "C:/work/game", rows: 10, graphVersion: 2 }) });
    const { actions, edits } = makeActions();
    const done = { branch: "main", before: 2, after: 1, changed: 0, dependents: [], pushed: "origin/main" };
    const push = (branch: string) =>
      actions.startPush({ remote: "origin", branch, remoteBranch: branch, setUpstream: false, forceWithLease: true, unlockPaths: [] });

    edits.done = done as unknown as typeof edits.done;
    await push("other");
    expect(edits.done?.pushed).toBe("origin/main");
    await push("main");
    expect(edits.done?.pushed).toBeNull();
  });

  it("a tag push runs beside writes, can be cancelled and retried", async () => {
    let answer = () => {};
    let cancel = true;
    const calls = mockCommands({
      push_tag: () =>
        new Promise<null>((resolve, reject) => {
          answer = () => (cancel ? reject("cancelled") : reject("could not read from remote"));
        }),
    });
    const { actions, session } = makeActions();

    const first = actions.pushTag("origin", "v1");
    expect(session.fetching?.op).toBe("push");
    expect(session.busy).toBe(false);
    await vi.waitFor(() => expect(calls).toHaveLength(1));
    answer();
    expect(await first).toBe(false);
    expect(session.notice).toBe("Push cancelled");
    expect(session.error).toBeNull();

    cancel = false;
    const second = actions.pushTag("origin", "v1");
    await vi.waitFor(() => expect(calls).toHaveLength(2));
    answer();
    await second;
    expect(session.error).toBe("could not read from remote");
    expect(session.retry?.label).toBe("Retry push");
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
