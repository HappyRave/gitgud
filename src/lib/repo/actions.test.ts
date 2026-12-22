import { describe, expect, it, vi } from "vitest";
import type { Row } from "$lib/api";
import { LfsFollow } from "$lib/lfs/follow.svelte";
import { Conflicts } from "$lib/merge/conflicts.svelte";
import { Failure } from "$lib/failure";
import { OverlapWatch } from "$lib/overlap/watch.svelte";
import { HistoryEdits } from "$lib/plan/edits.svelte";
import { mockCommands } from "$lib/test/ipc";
import { createRepoActions, LANDED_MS } from "./actions.svelte";
import { RepoCommands } from "./commands.svelte";
import { RepoExtras } from "./extras.svelte";
import { RepoMenus } from "./menus";
import { RepoNavigation } from "./navigation.svelte";
import { RepoSession } from "./session.svelte";

function makeTab() {
  const session = new RepoSession({ before: () => {}, after: () => {} });
  session.opened = { id: 7, root: "C:/work/game", rows: 10, graphVersion: 1, graphOrder: "date", state: null, refsMoved: false };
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
  const nav = new RepoNavigation({
    session,
    extras,
    edits,
    getLayout: () => "drawer",
    getRootEl: () => null,
    revealRow: vi.fn(),
    focusGraph: vi.fn(),
    focusWorking: vi.fn(),
    focusCommit: vi.fn(),
  });
  const actions = createRepoActions({ session, conflicts, extras, edits, watch, follow, nav });
  const commands = new RepoCommands({
    session,
    conflicts,
    extras,
    edits,
    nav,
    actions,
    getActive: () => true,
    getSuspended: () => false,
    openFind: vi.fn(),
  });
  const menus = new RepoMenus({ session, conflicts, extras, edits, nav, actions, commands });
  return { actions, nav, commands, menus, session, extras, edits };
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
  after: overrides.after ?? null,
  faded: overrides.faded ?? false,
});

describe("a repo tab", () => {
  it("computes command enablement and palette context from repo state", () => {
    const { commands } = makeTab();
    expect(commands.can).toMatchObject({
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

    const palette = commands.getPaletteContext();
    expect(palette).not.toBeNull();
    expect(palette?.repoId).toBe(7);
    expect(palette?.repoName).toBe("game");
    expect(palette?.actions.onsidebar).toBeDefined();
    expect(palette?.actions.branches).toHaveLength(1);
  });

  it("a pull holds back whatever else writes, and lets a push queue behind it", async () => {
    let land!: () => void;
    const outcome = { kind: "upToDate" as const };
    const calls = mockCommands({
      pull: () => new Promise((resolve) => (land = () => resolve({ opened: { id: 7, root: "C:/work/game", rows: 10, graphVersion: 1, graphOrder: "date", state: null, refsMoved: false }, outcome, lfs: null }))),
    });
    const { commands, menus, session } = makeTab();

    commands.runPull();
    await vi.waitFor(() => expect(calls).toHaveLength(1));
    expect([session.busy, session.writing]).toEqual([true, false]);
    expect(commands.can).toMatchObject({ push: true, stash: false, undo: false });
    expect(commands.getPaletteContext()?.actions.canBranchOps).toBe(false);
    expect(menus.waiting).toBe("another action is running");

    land();
    await vi.waitFor(() => expect(session.busy).toBe(false));
    expect(menus.waiting).toBeNull();
  });

  it("Escape leaves one thing at a time: the drawer, the open commit, the op log", () => {
    const { commands, nav } = makeTab();
    const escape = () => commands.handleKeydown(new KeyboardEvent("keydown", { key: "Escape" }));
    nav.toggleOpLog();
    nav.detail = { kind: "commit", id: "abc" };
    nav.sideOpen = true;

    escape();
    expect([nav.sideOpen, nav.detail?.kind]).toEqual([false, "commit"]);
    escape();
    expect([nav.detail, nav.inspector]).toEqual([null, "oplog"]);
    escape();
    expect(nav.inspector).toBe("working");
  });

  it("Commit, then pull goes to the commit box, out of the drawer and the history", () => {
    const { actions, nav } = makeTab();
    nav.sideOpen = true;
    nav.detail = { kind: "commit", id: "abc" };
    actions.commitThenPull();
    expect(actions.pullAfterCommit).toBe(true);
    expect([nav.sideOpen, nav.shownPane, nav.detail]).toEqual([false, "inspector", null]);
  });

  it("builds commitActions, mergeItems, and graph menuItems consistently", () => {
    const { menus, nav } = makeTab();
    const row = sampleRow();
    const { create, apply } = menus.commitActions(row);
    expect(create.map((m) => m.label)).toEqual(["New branch here…", "New tag here…"]);
    expect(apply.map((m) => m.label)).toEqual(["Cherry-pick…", "Revert…", "Reset main to here…"]);

    expect(menus.mergeItems(row).map((m) => m.label)).toEqual(["Merge feat into main…"]);

    const items = menus.menuItems(row, 10, 20);
    expect(items.filter((m) => m.group)).toHaveLength(4);
    const labels = items.map((m) => m.label);
    expect(labels).toContain("Merge feat into main…");
    expect(labels).toContain("Compare with main");
    expect(labels).toContain("Compare with working copy");

    menus.mergeItems(row)[0].run?.();
    expect(nav.ask).toEqual({ kind: "merge", rev: "feat", label: "feat" });
  });

  it("offers to stash and switch when edits stand in the way, to the branch that was asked for", async () => {
    const { actions, session } = makeTab();
    const stashed = vi.fn();
    mockCommands({
      branch_op: ({ op }) => {
        if (op.kind === "checkout") {
          throw new Failure("error: Your local changes…", "editsInTheWay", { files: ["Assets/a.cs", "Assets/b.cs"] });
        }
        if (op.kind === "stashAndCheckout") {
          stashed(op.option);
        }
        return session.opened!;
      },
      repo_state: () => ({ read: 0, status: session.status!, merge: null, rebase: null, sequencer: null, undo: null, redo: null }),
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
    const { menus, session } = makeTab();
    const why = (row: Row) => Object.fromEntries(menus.menuItems(row, 0, 0).flatMap((m) => (m.why ? [[m.label, m.why]] : [])));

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
      const opened = { id: 7, root: "C:/work/game", rows: 10, graphVersion: 1, graphOrder: "date" as const, state: null, refsMoved: false };
      const held = () => new Promise<typeof opened>((resolve) => writes.push(() => resolve(opened)));
      mockCommands({
        worktree_mutate: held,
        repo_state: () => ({
          read: 0,
          status: { root: "C:/work/game", head: { kind: "branch", name: "main" }, entries: [] },
          merge: null,
          rebase: null,
          sequencer: null,
          undo: null,
          redo: null,
        }),
      });
      const { actions } = makeTab();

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
      worktree_mutate: () => {
        throw new Error("index.lock exists");
      },
    });
    const { actions, session } = makeTab();

    actions.stage(["a.cs"]);
    expect(actions.pending.has("a.cs")).toBe(true);
    await vi.waitFor(() => expect(actions.pending.size).toBe(0));
    expect(actions.landed.size).toBe(0);
    expect(session.error?.message).toContain("index.lock exists");
  });

  it("startFetch uses presentRefs (no repo_state)", async () => {
    const calls = mockCommands({
      fetch: () => ({ id: 7, root: "C:/work/game", rows: 11, graphVersion: 2, graphOrder: "date", state: null, refsMoved: false }),
    });
    const { actions, session } = makeTab();
    const ok = await actions.startFetch();
    expect(ok).toBe(true);
    expect(calls.map((c) => c.cmd)).toEqual(["fetch"]);
    expect(session.opened?.graphVersion).toBe(2);
    expect(session.notice).toBe("Fetched");
  });

  it("a push of the rewritten branch takes the Done panel's force-push offer away", async () => {
    mockCommands({ push: () => ({ opened: { id: 7, root: "C:/work/game", rows: 10, graphVersion: 2, graphOrder: "date", state: null, refsMoved: false }, stillLocked: [] }) });
    const { actions, edits } = makeTab();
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
      remote_tag_op: () =>
        new Promise<null>((resolve, reject) => {
          answer = () => (cancel ? reject({ kind: "cancelled", message: "cancelled" }) : reject("could not read from remote"));
        }),
    });
    const { actions, session } = makeTab();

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
    expect(session.error?.message).toBe("could not read from remote");
    expect(session.retry?.label).toBe("Retry push");
  });

  it("a push hands its files to unlock along, and names the ones still locked", async () => {
    const calls = mockCommands({
      push: () => ({ opened: { id: 7, root: "C:/work/game", rows: 10, graphVersion: 2, graphOrder: "date", state: null, refsMoved: false }, stillLocked: ["Assets/b.png"] }),
    });
    const { actions, session } = makeTab();
    const ok = await actions.startPush({
      remote: "origin",
      branch: "main",
      remoteBranch: "main",
      setUpstream: false,
      forceWithLease: false,
      unlockPaths: ["Assets/a.png", "Assets/b.png"],
    });
    expect(ok).toBe(true);
    expect(calls).toHaveLength(1);
    expect(calls[0]).toMatchObject({ cmd: "push", args: { unlock: ["Assets/a.png", "Assets/b.png"] } });
    expect(session.opened?.graphVersion).toBe(2);
    expect(session.notice).toBe("Pushed main to origin/main");
    expect(session.error?.message).toBe("Pushed, but failed to unlock LFS file: Assets/b.png");
  });
});
