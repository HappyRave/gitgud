import { describe, expect, it, vi } from "vitest";
import type { CheckoutOption, Commands, Opened, ProposalSummary, PullOutcome, Row } from "$lib/api";
import { LfsFollow } from "$lib/lfs/follow.svelte";
import { Conflicts } from "$lib/merge/conflicts.svelte";
import { Failure } from "$lib/failure";
import { OverlapWatch } from "$lib/overlap/watch.svelte";
import { HistoryEdits } from "$lib/plan/edits.svelte";
import { mkOpened, repoState } from "$lib/test/fixtures";
import { mockCommands } from "$lib/test/ipc";
import { createRepoActions, LANDED_MS } from "./actions.svelte";
import { RepoCommands } from "./commands.svelte";
import { RepoExtras } from "./extras.svelte";
import { RepoMenus } from "./menus";
import { RepoNavigation } from "./navigation.svelte";
import { RepoSession } from "./session.svelte";

const game = (over: Partial<Opened> = {}) => mkOpened({ id: 7, root: "C:/work/game", rows: 10, graphVersion: 1, ...over });

function makeTab() {
  const session = new RepoSession({ before: () => {}, after: () => {} });
  session.opened = game();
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

const proposal = (id: string): ProposalSummary => ({
  id,
  commitId: "a".repeat(40),
  shortCommit: "aaaaaaa",
  baseId: "b".repeat(40),
  message: "Tune steering",
  why: "",
  agent: "claude-code",
  status: "pending",
  createdAt: 1_700_000_000,
  updatedAt: 1_700_000_000,
  files: ["a.txt"],
  riskFlags: [],
  comments: [],
  headMoved: false,
  staged: false,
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
      pull: () => new Promise((resolve) => (land = () => resolve({ opened: game(), outcome, lfs: null }))),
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

  it("an open proposal stays open when refs move, a stash doesn't: its number may name another", () => {
    const { nav, session } = makeTab();
    const moved = game({ graphVersion: 2 });
    nav.detail = { kind: "proposal", id: "p-1" };
    nav.beforeShow(moved, repoState());
    expect(nav.detail?.kind).toBe("proposal");
    nav.detail = { kind: "stash", id: "abc", index: 0 };
    nav.beforeShow(moved, repoState());
    expect(nav.detail).toBeNull();
    expect(session.opened?.graphVersion).toBe(1);
  });

  it.each([true, false])("approving a proposal leaves what you opened meanwhile (commit: %s)", async (commit) => {
    let land = () => {};
    mockCommands({
      proposal_op: () => new Promise((resolve) => (land = () => resolve({ ...game(), state: repoState() }))),
    });
    const { actions, nav } = makeTab();
    nav.detail = { kind: "proposal", id: "p-1" };
    const approving = actions.approveProposal(proposal("p-1"), "message", ["a.cs"], commit);
    await vi.waitFor(() => expect(nav.detail).not.toBeNull());
    nav.detail = { kind: "commit", id: "abc" };
    land();
    await approving;
    expect(nav.detail).toEqual({ kind: "commit", id: "abc" });
  });

  it("approving without a commit hands the message over until it's undone or committed", async () => {
    const calls = mockCommands({
      proposal_op: () => ({ ...game(), state: repoState() }),
      revert_op: () => ({ opened: { ...game(), state: repoState() }, action: "Approve proposal aaaaaaa", proposalId: "p-1" }),
      commit: () => ({ ...game(), state: repoState() }),
    });
    const { actions, nav, session } = makeTab();
    nav.detail = { kind: "proposal", id: "p-1" };
    await actions.approveProposal(proposal("p-1"), "Edited message", ["a.cs"], false);
    expect(calls[0].args).toMatchObject({ op: { kind: "approve", proposalId: "p-1", commit: false } });
    expect(session.notice).toBe("Proposal approved and staged · Ctrl+Z undoes it");
    expect(session.proposed.latest?.text).toBe("Edited message");
    expect(nav.detail).toBeNull();

    await actions.revert("undo");
    expect(session.proposed.latest).toBeNull();
    await actions.revert("redo");
    expect(session.proposed.latest?.text).toBe("Edited message");
    await actions.commit("Edited message");
    expect(session.proposed.latest).toBeNull();
  });

  it("undo says why it can't on one quiet line, without asking the backend", async () => {
    const { session, actions } = makeTab();
    const calls = mockCommands({});
    session.undoDrift = { short: "", title: "", reason: "5 commits were made outside gitgud.", time: null, changes: [], more: 0 };

    await actions.revert("undo");

    expect(session.notice).toBe("Nothing undone. 5 commits were made outside gitgud.");
    expect(session.error).toBeNull();
    expect(calls).toEqual([]);
  });

  it("an undo queued behind a write goes by the repo that write leaves", async () => {
    const { session, actions } = makeTab();
    session.undoDrift = { short: "", title: "", reason: "Stale.", time: null, changes: [], more: 0 };
    const calls = mockCommands({ revert_op: () => ({ opened: game({ state: repoState() }), action: "Stage a.txt" }) });

    void session.write(async () => game({ state: repoState({ undo: "Stage a.txt" }) }), undefined, "Staging…");
    await actions.revert("undo");

    expect(session.notice).toBe("Undid: Stage a.txt");
    expect(calls).toHaveLength(1);
  });

  it("a proposal that can't be staged stays open and hands nothing over", async () => {
    mockCommands({
      proposal_op: () => {
        throw { kind: "refused", message: "conflicts" };
      },
    });
    const { actions, nav, session } = makeTab();
    nav.detail = { kind: "proposal", id: "p-1" };
    await actions.approveProposal(proposal("p-1"), "message", ["a.cs"], false);
    expect(nav.detail).not.toBeNull();
    expect(session.proposed.latest).toBeNull();
  });

  it("approving a proposal that undoes a commit asks, then goes on", async () => {
    const reversions = [{ commit: "d".repeat(40), shortId: "ddddddd", subject: "Horde", author: "JG", paths: ["a.cs"] }];
    const calls = mockCommands({
      proposal_op: ({ op }) => {
        if (op.kind === "approve" && op.undoCommits) {
          return { ...game(), state: repoState() };
        }
        throw { kind: "undoesCommits", message: "undoes", reversions };
      },
    });
    const { actions, nav, session } = makeTab();
    nav.detail = { kind: "proposal", id: "p-1" };
    await actions.approveProposal(proposal("p-1"), "message", ["a.cs"], true);
    expect(session.error).toBeNull();
    expect(nav.detail).not.toBeNull();
    expect(nav.ask).toMatchObject({ kind: "undoCommits", reversions });
    if (nav.ask?.kind === "undoCommits") {
      nav.ask.run();
    }
    await vi.waitFor(() => expect(nav.detail).toBeNull());
    expect(calls.filter((c) => c.cmd === "proposal_op")).toHaveLength(2);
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
      unity_check_open_assets: () => false,
      branch_op: ({ op }) => {
        if (op.kind === "checkout") {
          throw new Failure("error: Your local changes…", "editsInTheWay", { files: ["Assets/a.cs", "Assets/b.cs"] });
        }
        if (op.kind === "stashAndCheckout") {
          stashed(op.option);
        }
        return session.opened!;
      },
      repo_state: () => repoState({ status: session.status! }),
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

  it("double-clicking a commit checks out the one thing there is to, or offers the choice", async () => {
    const { actions, nav, session } = makeTab();
    const detach: CheckoutOption = { kind: "detach", commit: "1234567890abcdef" };
    const feat: CheckoutOption = { kind: "switch", branch: "feat" };
    let options: CheckoutOption[] = [detach];
    const calls = mockCommands({
      checkout_options: () => options,
      unity_check_open_assets: () => false,
      branch_op: () => session.opened!,
      repo_state: () => repoState({ status: session.status! }),
    });
    const checkedOut = () => calls.filter((c) => c.cmd === "branch_op").map((c) => c.args);

    await actions.checkoutRow(sampleRow(), 40, 60);
    await vi.waitFor(() => expect(session.notice).toBe("Checked out 1234567 · Ctrl+Z undoes it"));
    expect(calls.find((c) => c.cmd === "checkout_options")?.args).toEqual({ id: 7, commit: "1234567890abcdef" });
    expect(checkedOut()).toEqual([{ id: 7, op: { kind: "checkoutOption", option: detach } }]);
    expect(nav.checkoutMenu).toBeNull();

    options = [feat, detach];
    await actions.checkoutRow(sampleRow(), 40, 60);
    expect(nav.checkoutMenu).toMatchObject({ x: 40, y: 60 });
    expect(nav.checkoutMenu!.items.map((i) => i.label)).toEqual(["Switch to feat", "Check out 1234567 (detached HEAD)"]);
    expect(checkedOut()).toHaveLength(1);
    nav.checkoutMenu!.items[0].run!();
    await vi.waitFor(() => expect(checkedOut().at(-1)).toEqual({ id: 7, op: { kind: "checkoutOption", option: feat } }));
  });

  it("rejects the proposals it is given, and shows which are left when one can't be", async () => {
    const { actions, nav, session, extras } = makeTab();
    let fails = false;
    const left = proposal("p-2");
    const calls = mockCommands({
      proposal_op: () => {
        if (fails) {
          throw "p-2 is locked";
        }
        return session.opened!;
      },
      repo_state: () => repoState({ status: session.status! }),
      repo_status_extras: () => ({
        changeStats: null,
        changeStatsError: null,
        proposals: { proposals: [left], unreadable: [] },
        proposalsError: null,
      }),
    });
    nav.detail = { kind: "proposal", id: "p-1" };

    await actions.rejectProposals(["p-1", "p-3"]);
    expect(calls.find((c) => c.cmd === "proposal_op")?.args).toMatchObject({ id: 7, op: { kind: "reject", proposalIds: ["p-1", "p-3"] } });
    expect(session.notice).toBe("2 proposals rejected");
    expect(nav.detail).toBeNull();

    fails = true;
    nav.detail = { kind: "proposal", id: "p-2" };
    await actions.rejectProposals(["p-2"]);
    expect(extras.proposalList).toEqual([left]);
    expect(nav.detail).toEqual({ kind: "proposal", id: "p-2" });
  });

  it("fast-forwards from the Reset dialog, asking first when Unity has the assets open", async () => {
    const { actions, nav, session } = makeTab();
    let unityOpen = true;
    const calls = mockCommands({
      unity_check_open_assets: () => unityOpen,
      fast_forward: () => session.opened!,
      repo_state: () => repoState({ status: session.status! }),
    });
    const moved = () => calls.filter((c) => c.cmd === "fast_forward").map((c) => c.args);
    const target = { kind: "reset", id: "a".repeat(40), shortId: "aaaaaaa", subject: "Tweak" } as const;

    actions.dialogActions.reset(target, "fastForward");
    await vi.waitFor(() => expect(nav.ask).toMatchObject({ kind: "openAssets", label: "Fast-forward to aaaaaaa" }));
    expect(moved()).toEqual([]);

    unityOpen = false;
    actions.dialogActions.reset(target, "fastForward");
    await vi.waitFor(() => expect(session.notice).toBe("Fast-forwarded to aaaaaaa · Ctrl+Z undoes it"));
    expect(moved()).toEqual([{ id: session.id, commit: target.id }]);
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

  it("Stage everything leaves conflicted files for you to resolve", async () => {
    const calls = mockCommands({ worktree_mutate: () => game(), repo_state: () => repoState() });
    const { actions, session } = makeTab();
    session.status!.entries.push({ path: "Assets/clash.cs", index: null, worktree: "modified", kind: "conflicted" });
    actions.stageEverything();
    await vi.waitFor(() => expect(calls.find((c) => c.cmd === "worktree_mutate")?.args).toEqual({ id: 7, action: { kind: "stage", paths: ["Assets/a.cs"] } }));
  });

  it("keeps each staged / unstaged file pending until its write lands, then settles it; a later click on a file keeps it pending", async () => {
    vi.useFakeTimers();
    try {
      const writes: (() => void)[] = [];
      const opened = game();
      const held = () => new Promise<typeof opened>((resolve) => writes.push(() => resolve(opened)));
      mockCommands({
        worktree_mutate: held,
        repo_state: () => repoState(),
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

  it.each([
    { outcome: { kind: "upToDate" }, notice: "Already up to date", rereads: false },
    { outcome: { kind: "fastForwarded" }, notice: "Pulled (fast-forward) · Ctrl+Z undoes it", rereads: true },
    { outcome: { kind: "merged" }, notice: "Pulled (merged) · Ctrl+Z undoes it", rereads: true },
    { outcome: { kind: "rebased" }, notice: "Pulled (rebased) · Ctrl+Z undoes it", rereads: true },
    { outcome: { kind: "conflicts" }, notice: "Pull stopped on conflicts", rereads: true },
  ] satisfies { outcome: PullOutcome; notice: string; rereads: boolean }[])(
    "a pull that ends as $outcome.kind says so, and rereads the files only when they moved",
    async ({ outcome, notice, rereads }) => {
      const calls = mockCommands({
        pull: () => ({ opened: game({ graphVersion: 2 }), outcome, lfs: null }),
        repo_state: () => repoState(),
      });
      const { actions, nav, session } = makeTab();
      expect(await actions.startPull("merge", true)).toBe(true);
      expect(calls[0]).toEqual({ cmd: "pull", args: { id: 7, strategy: "merge", remember: true } });
      expect(session.notice).toBe(notice);
      expect(session.opened?.graphVersion).toBe(2);
      expect(calls.some((c) => c.cmd === "repo_state")).toBe(rereads);
      expect(nav.ask).toBeNull();
    },
  );

  it("a pull of a diverged branch asks how to go on", async () => {
    const outcome: PullOutcome = { kind: "diverged", ahead: 1, behind: 2, upstream: "origin/main" };
    mockCommands({ pull: () => ({ opened: game(), outcome, lfs: null }) });
    const { actions, nav, session } = makeTab();
    await actions.startPull("auto", false);
    expect(nav.ask).toEqual({ kind: "pull", ahead: 1, behind: 2, upstream: "origin/main" });
    expect(session.notice).toBeNull();
  });

  it("startFetch uses presentRefs (no repo_state)", async () => {
    const calls = mockCommands({
      fetch: () => game({ rows: 11, graphVersion: 2 }),
    });
    const { actions, session } = makeTab();
    const ok = await actions.startFetch();
    expect(ok).toBe(true);
    expect(calls.map((c) => c.cmd)).toEqual(["fetch"]);
    expect(session.opened?.graphVersion).toBe(2);
    expect(session.notice).toBe("Fetched");
  });

  it("a push of the rewritten branch takes the Done panel's force-push offer away", async () => {
    mockCommands({ push: () => ({ opened: game({ graphVersion: 2 }), stillLocked: [] }) });
    const { actions, edits } = makeTab();
    const done = { branch: "main", before: 2, after: 1, changed: 0, dependents: [], pushed: "origin/main" };
    const push = (branch: string) =>
      actions.startPush({ remote: "origin", branch, remoteBranch: branch, setUpstream: false, lease: "b".repeat(40), unlockPaths: [] });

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

  it("deleting on the remote says delete when it's cancelled or fails, not push", async () => {
    let failure: unknown = { kind: "cancelled", message: "cancelled" };
    const refuse = () => Promise.reject(failure);
    mockCommands({ remote_tag_op: refuse, branch_op: refuse });
    const deletes = [
      ({ actions }: ReturnType<typeof makeTab>) => actions.confirmDeleteRemoteTag({ kind: "deleteRemoteTag", remote: "origin", tag: "v1" }),
      ({ actions }: ReturnType<typeof makeTab>) => actions.confirmDeleteBranch({ kind: "deleteBranch", type: "remote", branch: "feat", remote: "origin" }),
    ];
    for (const run of deletes) {
      const tab = makeTab();
      failure = { kind: "cancelled", message: "cancelled" };
      run(tab);
      await vi.waitFor(() => expect(tab.session.notice).toBe("Delete cancelled"));
      failure = "could not read from remote";
      run(tab);
      await vi.waitFor(() => expect(tab.session.retry?.label).toBe("Retry delete"));
    }
  });

  it("a row picked while the graph looks for a commit keeps the selection", async () => {
    let found = (_: number | null) => {};
    mockCommands({ graph_row_of: () => new Promise<number | null>((resolve) => (found = resolve)) });
    const { nav } = makeTab();
    const { revealRow } = (nav as unknown as { deps: { revealRow: ReturnType<typeof vi.fn> } }).deps;
    const settle = () => new Promise((r) => setTimeout(r));

    for (const later of [() => nav.selectRow(sampleRow()), () => nav.showProposal("p1"), () => nav.selectStashFromDrawer({ id: "s".repeat(40), index: 0 })]) {
      nav.revealInGraph("c".repeat(40));
      await settle();
      later();
      found(4);
      await settle();
      expect(revealRow).not.toHaveBeenCalled();
    }

    nav.inspectCommit("d".repeat(40));
    await settle();
    const older = found;
    nav.revealInGraph("e".repeat(40));
    await settle();
    older(1);
    found(6);
    await settle();
    expect(revealRow.mock.calls).toEqual([[6]]);
  });

  it("Abort operation stops what is under way: the rebase, the cherry-pick, or the merge", async () => {
    const calls = mockCommands({ repo_merge_op: () => game(), repo_state: () => repoState() });
    const { commands, session } = makeTab();
    const run = async (state: { rebasing?: object; sequencer?: object; merging?: object }) => {
      calls.length = 0;
      Object.assign(session, { rebasing: null, sequencer: null, merging: null, ...state });
      commands.handleErrorFix("abortMerge");
      await vi.waitFor(() => expect(calls.length).toBeGreaterThan(0));
      await vi.waitFor(() => expect(session.busy).toBe(false));
      return calls.flatMap((c) => (c.cmd === "repo_merge_op" ? [(c.args as Commands["repo_merge_op"]["args"]).op] : []));
    };
    expect(await run({ rebasing: {} })).toEqual([{ kind: "rebaseStep", step: "abort" }]);
    expect(await run({ sequencer: { kind: "cherryPick" } })).toEqual([{ kind: "sequencerStep", step: "abort" }]);
    expect(await run({ merging: {} })).toEqual([{ kind: "mergeAbort" }]);
  });

  it("a push hands its files to unlock along, and names the ones still locked", async () => {
    const calls = mockCommands({
      push: () => ({ opened: game({ graphVersion: 2 }), stillLocked: ["Assets/b.png"] }),
    });
    const { actions, session } = makeTab();
    const ok = await actions.startPush({
      remote: "origin",
      branch: "main",
      remoteBranch: "main",
      setUpstream: false,
      lease: null,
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
