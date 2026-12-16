import { describe, expect, it, vi } from "vitest";
import type { Branch, LfsLock, ProposalSummary, RemoteInfo, StackLevel, Status, WorktreeInfo } from "$lib/api";
import type { MenuContent } from "$lib/components/ContextMenu.svelte";
import { mockCommands } from "$lib/test/ipc";
import type { RepoActions } from "./actions.svelte";
import { branchFolderMenu, lockMenu, proposalMenu, remoteMenu, stackLevelMenu, stackMenu, unreadableMenu, workingMenu, worktreeMenu } from "./rowMenus";

function fakeActions(over: Record<string, unknown> = {}) {
  return {
    root: "C:/work/boat",
    waiting: null,
    blocked: null,
    can: { stash: true },
    fromDrawer: (run: unknown) => run,
    showProposal: vi.fn(),
    rejectProposals: vi.fn(),
    revealInGraph: vi.fn(),
    proposeWorktree: vi.fn(),
    openBranchCreate: vi.fn(),
    openStackPr: vi.fn(),
    runRestack: vi.fn(),
    unlockFile: vi.fn(),
    openSettings: vi.fn(),
    reportError: vi.fn(),
    localBranch: (name: string): Partial<Branch> => ({ name, current: false, upstream: null }),
    refs: () => ({ current: "main", remotes: [{ name: "origin", branches: [] }], waiting: null, blocked: null, oncheckout: vi.fn(), onmerge: vi.fn(), onrebase: vi.fn() }),
    ...over,
  } as unknown as RepoActions;
}

const labels = (menu: MenuContent | null) => menu?.items.map((i) => (i.why ? `${i.label} (${i.why})` : i.label));
const pick = (menu: MenuContent | null, label: string) => menu!.items.find((i) => i.label === label)!.run!();

const proposal = { id: "p1", commitId: "abc", agent: "claude-code", message: "Fix the hull\n\nIt leaked." } as ProposalSummary;

describe("row menus", () => {
  it("a proposal: its review, its place in the history, reject last", () => {
    const actions = fakeActions();
    const menu = proposalMenu(actions, proposal);
    expect([menu.title, menu.detail]).toEqual(["Fix the hull", "claude-code"]);
    expect(labels(menu)).toEqual(["Review", "Approve…", "Ask for changes…", "Show in history", "Copy the proposal's id", "Reject"]);
    pick(menu, "Ask for changes…");
    expect(actions.showProposal).toHaveBeenCalledWith("p1", "changes");
    pick(menu, "Show in history");
    expect(actions.revealInGraph).toHaveBeenCalledWith("abc");
    pick(menu, "Reject");
    expect(actions.rejectProposals).toHaveBeenCalledWith(["p1"]);
  });

  it("an unreadable proposal: why, its id, and Remove", () => {
    const removeUnreadableProposal = vi.fn();
    const menu = unreadableMenu(fakeActions({ removeUnreadableProposal }), { id: "p-9", reason: "EOF while parsing" });
    expect([menu.title, menu.detail]).toEqual(["Unreadable proposal", "EOF while parsing"]);
    expect(labels(menu)).toEqual(["Copy the proposal's id", "Remove"]);
    pick(menu, "Remove");
    expect(removeUnreadableProposal).toHaveBeenCalledWith("p-9");
  });

  it("one of several selected proposals: only what applies to them all", () => {
    const actions = fakeActions();
    const menu = proposalMenu(actions, proposal, ["p1", "p2"]);
    expect([menu.title, labels(menu)]).toEqual(["2 proposals", ["Reject these 2"]]);
    pick(menu, "Reject these 2");
    expect(actions.rejectProposals).toHaveBeenCalledWith(["p1", "p2"]);
  });

  it("a worktree says when it has nothing to propose", () => {
    const worktree = { path: "C:/work/boat-agent", branch: "agent/hull", dirtyCount: 0 } as WorktreeInfo;
    expect(labels(worktreeMenu(fakeActions(), worktree))?.[0]).toBe("Propose its changes (no changes)");
    expect(labels(worktreeMenu(fakeActions(), { ...worktree, dirtyCount: 2 }))?.[0]).toBe("Propose its changes");
  });

  it("a branch folder starts a branch inside it", () => {
    const actions = fakeActions();
    pick(branchFolderMenu(actions, "feature/max/", true, vi.fn()), "New branch in feature/max/…");
    expect(actions.openBranchCreate).toHaveBeenCalledWith(undefined, "feature/max/");
  });

  it("a stack's level is its branch, with its own pull request", () => {
    const actions = fakeActions();
    const level = { branch: "hull-2", base: "hull-1", prUrl: "https://example.com/pr", needsRestack: false } as StackLevel;
    const menu = stackLevelMenu(actions, level);
    expect(menu?.title).toBe("hull-2");
    pick(menu, "Open pull request");
    expect(actions.openStackPr).toHaveBeenCalledWith("https://example.com/pr");
    expect(labels(stackLevelMenu(actions, { ...level, prUrl: null }))).not.toContain("Open pull request");
    expect(labels(stackMenu(actions, "main", [level]))).toEqual(["Restack (already up to date)"]);
    pick(stackMenu(actions, "main", [{ ...level, needsRestack: true }]), "Restack");
    expect(actions.runRestack).toHaveBeenCalledWith("hull-2", "main");
  });

  it("someone else's lock is broken, yours is released", () => {
    const actions = fakeActions();
    const lock = { path: "Art/hull.psd", owner: "Sam", ours: false } as LfsLock;
    pick(lockMenu(actions, lock), "Force unlock…");
    expect(actions.unlockFile).toHaveBeenCalledWith("Art/hull.psd", true);
    pick(lockMenu(actions, { ...lock, ours: true }), "Unlock");
    expect(actions.unlockFile).toHaveBeenCalledWith("Art/hull.psd", false);
  });

  it("a remote opens on the web when its URL names a page", async () => {
    const origin: RemoteInfo = { name: "origin", url: "git@github.com:x/boat.git", pushUrl: null, transport: "ssh", swapped: null, web: "https://github.com/x/boat" };
    let remotes = [origin];
    const calls = mockCommands({ remote_list: () => remotes, open_external_url: () => null });
    const actions = fakeActions();
    const menu = await remoteMenu(actions, 1, "origin");
    expect([menu.title, menu.detail]).toEqual(["origin", "github.com"]);
    expect(labels(menu)).toEqual(["Fetch origin", "Open on the web", "Copy URL", "Edit remote…"]);
    pick(menu, "Open on the web");
    await vi.waitFor(() => expect(calls.at(-1)).toEqual({ cmd: "open_external_url", args: { url: "https://github.com/x/boat" } }));
    pick(menu, "Edit remote…");
    expect(actions.openSettings).toHaveBeenCalledWith("sec-remotes");

    remotes = [{ ...origin, url: "C:/bare", web: null }, { ...origin, name: "fork" }];
    expect(labels(await remoteMenu(actions, 1, "origin"))).toEqual(["Fetch every remote", "Copy URL", "Edit remote…"]);
  });

  it("the uncommitted changes say what's missing", () => {
    const status = (entries: Partial<Status["entries"][number]>[]) => ({ root: "C:/work/boat", head: { kind: "branch", name: "main" }, entries }) as Status;
    expect(labels(workingMenu(fakeActions(), status([])))).toEqual([
      "Commit… (no changes)",
      "Stage everything (no changes)",
      "Stash… (no changes)",
      "Compare with HEAD (no changes)",
    ]);
    expect(labels(workingMenu(fakeActions(), status([{ path: "a", kind: "tracked", index: "modified", worktree: null }])))).toEqual([
      "Commit…",
      "Stage everything (already staged)",
      "Stash…",
      "Compare with HEAD",
    ]);
    expect(labels(workingMenu(fakeActions({ blocked: "a merge is in progress" }), status([{ path: "a", kind: "untracked" }])))?.[1]).toBe(
      "Stage everything (a merge is in progress)",
    );
  });
});
