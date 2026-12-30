import { describe, expect, it, vi } from "vitest";
import type { Branch, LfsLock, ProposalSummary, RemoteInfo, StackLevel, Status, WorktreeInfo } from "$lib/api";
import type { MenuContent } from "$lib/menu";
import { mockCommands } from "$lib/test/ipc";
import { RepoMenus } from "./menus";
import { branchFolderMenu, lockMenu, proposalMenu, remoteMenu, stackLevelMenu, stackMenu, unreadableMenu, workingMenu, worktreeMenu } from "./rowMenus";

function fakeMenus() {
  return {
    waiting: null,
    blocked: null,
    conflicted: null,
    refs: () => ({ current: "main", remotes: [{ name: "origin", branches: [] }], waiting: null, blocked: null, oncheckout: vi.fn(), onmerge: vi.fn(), onrebase: vi.fn() }),
    deps: {
      session: { root: "C:/work/boat", reportError: vi.fn() },
      extras: { localBranch: (name: string): Partial<Branch> => ({ name, current: false, upstream: null }) },
      nav: {
        fromDrawer: (run: unknown) => run,
        showProposal: vi.fn(),
        revealInGraph: vi.fn(),
        openBranchCreate: vi.fn(),
        openSettings: vi.fn(),
      },
      actions: {
        rejectProposals: vi.fn(),
        removeUnreadableProposal: vi.fn(),
        proposeWorktree: vi.fn(),
        openStackPr: vi.fn(),
        runRestack: vi.fn(),
        unlockFile: vi.fn(),
      },
      commands: { can: { stash: true } },
    },
  } as unknown as RepoMenus;
}

const labels = (menu: MenuContent | null) => menu?.items.map((i) => (i.why ? `${i.label} (${i.why})` : i.label));
const pick = (menu: MenuContent | null, label: string) => menu!.items.find((i) => i.label === label)!.run!();

const proposal = { id: "p1", commitId: "abc", agent: "claude-code", message: "Fix the hull\n\nIt leaked." } as ProposalSummary;

describe("row menus", () => {
  it("a proposal: its review, its place in the history, reject last", () => {
    const menus = fakeMenus();
    const menu = proposalMenu(menus,proposal);
    expect([menu.title, menu.detail]).toEqual(["Fix the hull", "claude-code"]);
    expect(labels(menu)).toEqual(["Review", "Approve…", "Ask for changes…", "Show in history", "Copy the proposal's id", "Reject"]);
    pick(menu, "Ask for changes…");
    expect(menus.deps.nav.showProposal).toHaveBeenCalledWith("p1", "changes");
    pick(menu, "Show in history");
    expect(menus.deps.nav.revealInGraph).toHaveBeenCalledWith("abc");
    pick(menu, "Reject");
    expect(menus.deps.actions.rejectProposals).toHaveBeenCalledWith(["p1"]);
  });

  it("an unreadable proposal: why, its id, and Remove", () => {
    const menus = fakeMenus();
    const menu = unreadableMenu(menus, { id: "p-9", reason: "EOF while parsing" });
    expect([menu.title, menu.detail]).toEqual(["Unreadable proposal", "EOF while parsing"]);
    expect(labels(menu)).toEqual(["Copy the proposal's id", "Remove"]);
    pick(menu, "Remove");
    expect(menus.deps.actions.removeUnreadableProposal).toHaveBeenCalledWith("p-9");
  });

  it("one of several selected proposals: only what applies to them all", () => {
    const menus = fakeMenus();
    const menu = proposalMenu(menus,proposal, ["p1", "p2"]);
    expect([menu.title, labels(menu)]).toEqual(["2 proposals", ["Reject these 2"]]);
    pick(menu, "Reject these 2");
    expect(menus.deps.actions.rejectProposals).toHaveBeenCalledWith(["p1", "p2"]);
  });

  it("a worktree says when it has nothing to propose", () => {
    const worktree = { path: "C:/work/boat-agent", branch: "agent/hull", dirtyCount: 0 } as WorktreeInfo;
    expect(labels(worktreeMenu(fakeMenus(), worktree))?.[0]).toBe("Propose its changes (no changes)");
    expect(labels(worktreeMenu(fakeMenus(), { ...worktree, dirtyCount: 2 }))?.[0]).toBe("Propose its changes");
  });

  it("a branch folder starts a branch inside it", () => {
    const menus = fakeMenus();
    pick(branchFolderMenu(menus,"feature/max/", true, vi.fn()), "New branch in feature/max/…");
    expect(menus.deps.nav.openBranchCreate).toHaveBeenCalledWith(undefined, "feature/max/");
  });

  it("a stack's level is its branch, with its own pull request", () => {
    const menus = fakeMenus();
    const level = { branch: "hull-2", base: "hull-1", prUrl: "https://example.com/pr", needsRestack: false } as StackLevel;
    const menu = stackLevelMenu(menus,level);
    expect(menu?.title).toBe("hull-2");
    pick(menu, "Open pull request");
    expect(menus.deps.actions.openStackPr).toHaveBeenCalledWith("https://example.com/pr");
    expect(labels(stackLevelMenu(menus,{ ...level, prUrl: null }))).not.toContain("Open pull request");
    expect(labels(stackMenu(menus,"main", [level]))).toEqual(["Restack (already up to date)"]);
    pick(stackMenu(menus,"main", [{ ...level, needsRestack: true }]), "Restack");
    expect(menus.deps.actions.runRestack).toHaveBeenCalledWith("hull-2", "main");
  });

  it("someone else's lock is broken, yours is released", () => {
    const menus = fakeMenus();
    const lock = { path: "Art/hull.psd", owner: "Sam", ours: false } as LfsLock;
    pick(lockMenu(menus,lock), "Force unlock…");
    expect(menus.deps.actions.unlockFile).toHaveBeenCalledWith("Art/hull.psd", true);
    pick(lockMenu(menus,{ ...lock, ours: true }), "Unlock");
    expect(menus.deps.actions.unlockFile).toHaveBeenCalledWith("Art/hull.psd", false);
  });

  it("a remote opens on the web when its URL names a page", async () => {
    const origin: RemoteInfo = { name: "origin", url: "git@github.com:x/boat.git", pushUrl: null, transport: "ssh", swapped: null, web: "https://github.com/x/boat" };
    let remotes = [origin];
    const calls = mockCommands({ remote_list: () => remotes, open_external_url: () => null });
    const menus = fakeMenus();
    const menu = await remoteMenu(menus,1, "origin");
    expect([menu.title, menu.detail]).toEqual(["origin", "github.com"]);
    expect(labels(menu)).toEqual(["Fetch origin", "Open on the web", "Copy URL", "Edit remote…"]);
    pick(menu, "Open on the web");
    await vi.waitFor(() => expect(calls.at(-1)).toEqual({ cmd: "open_external_url", args: { url: "https://github.com/x/boat" } }));
    pick(menu, "Edit remote…");
    expect(menus.deps.nav.openSettings).toHaveBeenCalledWith("sec-remotes");

    remotes = [{ ...origin, url: "C:/bare", web: null }, { ...origin, name: "fork" }];
    expect(labels(await remoteMenu(menus,1, "origin"))).toEqual(["Fetch every remote", "Copy URL", "Edit remote…"]);
  });

  it("the uncommitted changes say what's missing", () => {
    const status = (entries: Partial<Status["entries"][number]>[]) => ({ root: "C:/work/boat", head: { kind: "branch", name: "main" }, entries }) as Status;
    expect(labels(workingMenu(fakeMenus(), status([])))).toEqual([
      "Commit… (no changes)",
      "Stage everything (no changes)",
      "Stash… (no changes)",
      "Compare with HEAD (no changes)",
    ]);
    expect(labels(workingMenu(fakeMenus(), status([{ path: "a", kind: "tracked", index: "modified", worktree: null }])))).toEqual([
      "Commit…",
      "Stage everything (already staged)",
      "Stash…",
      "Compare with HEAD",
    ]);
  });

  it("staging and stashing wait for a conflict, not for a rebase paused to edit a commit", () => {
    const menusIn = (view: object | null) =>
      new RepoMenus({
        session: { busy: false, stopped: "a rebase is in progress" },
        conflicts: { view },
        nav: {},
        actions: {},
        commands: { can: { stash: true } },
      } as unknown as ConstructorParameters<typeof RepoMenus>[0]);
    const status = { root: "C:/work/boat", head: { kind: "branch", name: "main" }, entries: [{ path: "a", kind: "untracked" }] } as unknown as Status;
    const shown = (view: object | null) => labels(workingMenu(menusIn(view), status))?.slice(1, 3);
    expect(shown({})).toEqual(["Stage everything (a rebase is in progress)", "Stash… (a rebase is in progress)"]);
    expect(shown(null)).toEqual(["Stage everything", "Stash…"]);
    expect(menusIn(null).blocked, "a checkout still waits").toBe("a rebase is in progress");
  });
});
