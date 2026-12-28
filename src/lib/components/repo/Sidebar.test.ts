import { fireEvent, render, screen, within } from "@testing-library/svelte";
import { tick } from "svelte";
import { describe, expect, it, vi } from "vitest";
import type { Branches, ProposalSummary, StashEntry, TagInfo } from "$lib/api";
import { mockCommands } from "$lib/test/ipc";
import { fakeRepoTab } from "$lib/test/repoTab.svelte";
import Sidebar from "./Sidebar.svelte";

const DATA: Branches = {
  local: [
    { name: "master", current: true, upstream: "origin/master", ahead: 1, behind: 0 },
    { name: "feature/stack", current: false, upstream: "origin/feature/stack", ahead: 3, behind: 2 },
    { name: "conflict/ours", current: false, upstream: null, ahead: 0, behind: 0 },
  ],
  remotes: [{ name: "origin", branches: ["origin/master", "origin/feature/stack"] }],
  fetched: null,
};

interface SidebarOpts {
  data?: Branches | null;
  tags?: TagInfo[];
  stashList?: StashEntry[];
  stashError?: string | null;
  stopped?: string | null;
  workingOpen?: boolean;
  changesCount?: number;
  oplogOpen?: boolean;
  proposals?: ProposalSummary[];
  unreadable?: { id: string; reason: string }[];
  selectedProposal?: string | null;
}

/** The sidebar in a fake repo tab, whose actions the tests read. */
function mount(opts: SidebarOpts = {}) {
  const calls = mockCommands({});
  const stopped = opts.stopped ?? null;
  const changesCount = opts.changesCount ?? 0;
  const workingOpen = opts.workingOpen ?? true;
  const oplogOpen = opts.oplogOpen ?? false;
  const selectedProposal = opts.selectedProposal ?? null;
  const branchData = opts.data === undefined ? DATA : opts.data;
  const { tab, context } = fakeRepoTab({
    session: {
      id: 4,
      opened: { id: 4, root: "C:/r" } as never,
      stopped,
      status: { root: "C:/r", head: { kind: "branch", name: "master" }, entries: Array.from({ length: changesCount }) as never },
    },
    nav: {
      inspector: oplogOpen ? "oplog" : "working",
      detail: selectedProposal ? ({ kind: "proposal", id: selectedProposal } as never) : null,
    },
    edits: {
      planning: workingOpen ? null : ({} as never),
    },
    conflicts: {
      view: stopped ? ({} as never) : null,
    },
    extras: {
      branchData,
      currentBranch: branchData?.local.find((b) => b.current) ?? null,
      tagList: opts.tags ?? [],
      stashList: opts.stashList ?? [],
      stashError: opts.stashError ?? null,
      activeProposals: opts.proposals ?? [],
      unreadableProposals: opts.unreadable ?? [],
    },
  });
  const view = render(Sidebar, { context });
  return { calls, view, tab, nav: tab.nav, actions: tab.actions };
}

const branchRows = () =>
  within(screen.getByRole("region", { name: "Branches" }))
    .getAllByRole("button")
    .filter((b) => b.classList.contains("it"))
    .map((b) => b.textContent);

describe("Sidebar", () => {
  it("draws only the first of thousands of tags", () => {
    const tags = Array.from({ length: 5000 }, (_, i) => ({ name: `v${i}`, target: `t${i}`, shortTarget: `t${i}`, annotated: false }) as TagInfo);
    mount({ tags });
    const section = screen.getByRole("region", { name: "Tags" });
    expect(section).toHaveTextContent("5000");
    expect(within(section).getAllByRole("button", { name: /^v\d/ })).toHaveLength(400);
  });

  it("shows branches in folders with the current one ticked and ahead / behind", async () => {
    const { calls } = mount();
    await screen.findByText("stack");

    expect(branchRows()).toEqual(["master1", "conflict/", "ours", "feature/", "stack3 2"]);
    expect(screen.getByRole("button", { current: true }).querySelectorAll(".icon")).toHaveLength(2);
    expect(calls, "the tab reads the lists, not the sidebar").toEqual([]);
  });

  it("folds a folder", async () => {
    mount();
    await fireEvent.click(await screen.findByRole("button", { name: /feature\// }));

    expect(branchRows()).toEqual(["master1", "conflict/", "ours", "feature/"]);
    expect(screen.getByRole("button", { name: /feature\// })).toHaveAttribute("aria-expanded", "false");
  });

  it("double-click or Enter checks out; the current branch can't be", async () => {
    const { actions } = mount();
    await screen.findByText("stack");

    await fireEvent.dblClick(screen.getByRole("button", { name: /stack/ }));
    await fireEvent.keyDown(screen.getByRole("button", { name: /ours/ }), { key: "Enter" });
    await fireEvent.dblClick(screen.getByRole("button", { name: /master/ }));

    expect(actions.guardedCheckout.mock.calls).toEqual([["feature/stack"], ["conflict/ours"]]);
  });

  it("opens a remote to list its branches", async () => {
    mount();
    const remotes = await screen.findByRole("region", { name: "Remotes" });
    await within(remotes).findByText("origin");
    expect(within(remotes).queryByText("master")).toBeNull();

    await fireEvent.click(within(remotes).getByRole("button", { name: /origin/ }));

    expect(within(remotes).getByText("master")).toBeInTheDocument();
    expect(within(remotes).getByTitle(/^origin\/feature\/stack/)).toHaveTextContent("stack");

    await fireEvent.click(within(remotes).getByRole("button", { name: /^feature\// }));
    expect(within(remotes).queryByText("stack")).toBeNull();
  });

  it("has the op log entry", async () => {
    const { nav } = mount({ oplogOpen: true });

    await fireEvent.click(screen.getByRole("button", { name: "Op log" }));

    expect(nav.toggleOpLogFromDrawer).toHaveBeenCalled();
    expect(screen.getByRole("button", { name: "Op log" })).toHaveAttribute("aria-pressed", "true");
  });

  it("shows Working copy with its change count", async () => {
    const { nav } = mount({ workingOpen: false, changesCount: 3 });
    const btn = await screen.findByRole("button", { name: "Working copy" });
    expect(btn).toHaveTextContent("3");
    expect(btn).toHaveAttribute("aria-pressed", "false");

    await fireEvent.click(btn);
    expect(nav.openWorkingFromDrawer).toHaveBeenCalledTimes(1);
  });

  it("shows the lists it is given", async () => {
    const { tab } = mount();
    await screen.findByText("stack");

    tab.extras.branchData = { ...DATA, local: DATA.local.slice(0, 1) };
    await tick();

    expect(screen.queryByText("stack")).toBeNull();
  });

  it("right-click on a branch offers check out, merge into and rebase onto it", async () => {
    const { nav, actions } = mount();
    await screen.findByText("stack");

    await fireEvent.contextMenu(screen.getByRole("button", { name: /stack/ }), { clientX: 30, clientY: 40 });
    const items = screen.getAllByRole("menuitem").map((i) => i.textContent?.trim());
    expect(items).toEqual(expect.arrayContaining(["Check out Dbl-click", "Merge into master…", "Rebase master onto it…"]));
    expect(screen.getByRole("menu", { name: "feature/stack" })).toBeInTheDocument();

    await fireEvent.click(screen.getByRole("menuitem", { name: /Merge/ }));
    expect(nav.openMerge).toHaveBeenCalledWith("feature/stack");
    expect(screen.queryByRole("menu")).toBeNull();
    expect(actions.guardedCheckout).not.toHaveBeenCalled();

    await fireEvent.contextMenu(screen.getByRole("button", { name: /stack/ }), { clientX: 30, clientY: 40 });
    await fireEvent.click(screen.getByRole("menuitem", { name: /Rebase/ }));
    expect(nav.openRebase).toHaveBeenCalledWith("feature/stack");
  });

  it("compares a branch with the current one when asked", async () => {
    const { nav } = mount();
    await screen.findByText("stack");

    await fireEvent.contextMenu(screen.getByRole("button", { name: /stack/ }), { clientX: 30, clientY: 40 });
    await fireEvent.click(screen.getByRole("menuitem", { name: "Compare with master" }));
    expect(nav.compareBranch).toHaveBeenCalledWith("feature/stack");
  });

  it("offers merge on remote branches, and Esc closes the menu", async () => {
    const { nav } = mount();
    const remotes = await screen.findByRole("region", { name: "Remotes" });
    await fireEvent.click(await within(remotes).findByRole("button", { name: /origin/ }));

    await fireEvent.contextMenu(within(remotes).getByRole("button", { name: "stack" }));
    expect(screen.getAllByRole("menuitem").map((i) => i.textContent?.trim())).toEqual(
      expect.arrayContaining(["Merge into master…", "Rebase master onto it…"]),
    );
    await fireEvent.keyDown(window, { key: "Escape" });

    expect(screen.queryByRole("menu")).toBeNull();
    expect(nav.openMerge).not.toHaveBeenCalled();
  });

  it("during a merge: no checkout, merge disabled", async () => {
    const { actions } = mount({ stopped: "a merge is in progress" });
    await screen.findByText("stack");

    await fireEvent.dblClick(screen.getByRole("button", { name: /stack/ }));
    await fireEvent.contextMenu(screen.getByRole("button", { name: /stack/ }));

    expect(actions.guardedCheckout).not.toHaveBeenCalled();
    for (const name of [/Check out/, /Merge/, /Rebase/]) {
      expect(screen.getByRole("menuitem", { name })).toBeDisabled();
    }
  });

  it("during a merge: a remote branch can't be deleted either", async () => {
    mount({ stopped: "a merge is in progress" });
    const remotes = screen.getByRole("region", { name: "Remotes" });
    await fireEvent.click(await within(remotes).findByRole("button", { name: /origin/ }));
    await fireEvent.contextMenu(within(remotes).getByText("stack"));

    expect(screen.getByRole("menuitem", { name: /Delete/ })).toBeDisabled();
  });

  it("wires + button, F2/Delete keys, upstream, remote checkout, and PR links", async () => {
    const { nav, actions } = mount({
      data: {
        local: [
          { name: "master", current: true, upstream: "origin/master", ahead: 1, behind: 0 },
          { name: "feature/stack", current: false, upstream: null, ahead: 0, behind: 0 },
        ],
        remotes: [{ name: "origin", branches: ["origin/master", "origin/feature/stack"] }],
        fetched: null,
      },
    });
    await screen.findByText("stack");

    await fireEvent.click(screen.getByRole("button", { name: "New branch" }));
    expect(nav.openBranchCreate).toHaveBeenCalledWith();

    const stackBtn = screen.getByRole("button", { name: /stack/ });
    await fireEvent.keyDown(stackBtn, { key: "F2" });
    expect(nav.openBranchRename).toHaveBeenCalledWith("feature/stack");
    await fireEvent.keyDown(stackBtn, { key: "Delete" });
    expect(actions.deleteBranch).toHaveBeenCalledWith("feature/stack");
    await fireEvent.keyDown(screen.getByRole("button", { name: /master/ }), { key: "Delete" });
    expect(actions.deleteBranch).toHaveBeenCalledTimes(1);

    await fireEvent.contextMenu(stackBtn);
    await fireEvent.click(screen.getByRole("menuitem", { name: "Set upstream origin/feature/stack" }));
    expect(actions.setBranchUpstream).toHaveBeenCalledWith("feature/stack", "origin/feature/stack");

    await fireEvent.contextMenu(screen.getByRole("button", { name: /master/ }));
    await fireEvent.click(screen.getByRole("menuitem", { name: "Unset upstream origin/master" }));
    expect(actions.setBranchUpstream).toHaveBeenCalledWith("master", null);

    await fireEvent.contextMenu(stackBtn);
    await fireEvent.click(screen.getByRole("menuitem", { name: "Open pull request" }));
    expect(actions.openPrForBranch).toHaveBeenCalledWith("feature/stack");

    const remotes = screen.getByRole("region", { name: "Remotes" });
    await fireEvent.click(within(remotes).getByRole("button", { name: /origin/ }));
    const remoteBranch = within(remotes).getByRole("button", { name: "stack" });
    await fireEvent.contextMenu(remoteBranch);
    await fireEvent.click(screen.getByRole("menuitem", { name: "Check out…" }));
    expect(nav.openCheckoutRemote).toHaveBeenCalledWith("origin/feature/stack");

    await fireEvent.contextMenu(remoteBranch);
    await fireEvent.click(screen.getByRole("menuitem", { name: "Delete on origin…" }));
    expect(actions.deleteBranch).toHaveBeenCalledWith("feature/stack", "origin");
  });

  it("doesn't offer another branch that ends with the same name as upstream", async () => {
    mount({ data: { ...DATA, local: [{ name: "stack", current: false, upstream: null, ahead: 0, behind: 0 }] } });

    await fireEvent.contextMenu(await screen.findByRole("button", { name: /stack/ }));

    expect(screen.queryByRole("menuitem", { name: /Set upstream/ })).toBeNull();
  });

  it("says when the stashes can't be read, and asks for them again on Retry", async () => {
    const { tab } = mount({ stashError: "bad reflog" });

    const section = await screen.findByRole("region", { name: "Stashes" });
    expect(within(section).getByRole("alert")).toHaveTextContent("bad reflog");
    await fireEvent.click(within(section).getByRole("button", { name: "Retry" }));
    expect(tab.extras.refsRetries).toBe(1);
  });

  it("shows stashes section and handles select, pop, apply and drop", async () => {
    const stash = { index: 0, shortId: "stash@{0}", id: "s0".repeat(20), parentId: "b0".repeat(20), branch: "master", message: "WIP lighting", time: 1_700_000_000 };
    const { nav, actions } = mount({ stashList: [stash] });

    const stashes = await screen.findByRole("region", { name: "Stashes" });
    const row = within(stashes).getByRole("button", { name: /WIP lighting/ });
    await fireEvent.click(row);
    expect(nav.selectStashFromDrawer).toHaveBeenCalledWith(stash);

    await fireEvent.contextMenu(row);
    await fireEvent.click(screen.getByRole("menuitem", { name: "Pop" }));
    expect(actions.stashPop).toHaveBeenCalledWith(stash);

    await fireEvent.contextMenu(row);
    await fireEvent.click(screen.getByRole("menuitem", { name: "Apply, and keep it" }));
    expect(actions.stashApply).toHaveBeenCalledWith(stash);

    await fireEvent.contextMenu(row);
    await fireEvent.click(screen.getByRole("menuitem", { name: "Drop" }));
    expect(actions.stashDrop).toHaveBeenCalledWith(stash);
  });

  describe("Inbox", () => {
    const proposal = (id: string): ProposalSummary => ({
      id,
      commitId: "c".repeat(40),
      shortCommit: "ccccccc",
      baseId: "b".repeat(40),
      message: `wip ${id}`,
      why: "",
      agent: "claude",
      status: "pending",
      createdAt: 0,
      updatedAt: 0,
      files: [],
      riskFlags: [],
      comments: [],
      headMoved: false,
      staged: false,
    });

    function inbox(selectedProposal: string | null = null) {
      const { nav, actions } = mount({ proposals: ["p1", "p2", "p3", "p4"].map(proposal), selectedProposal });
      const region = screen.getByRole("region", { name: "Inbox" });
      const row = (id: string) => within(region).getByRole("button", { name: new RegExp(`wip ${id}`) });
      return { region, row, select: nav.selectProposalFromDrawer, reject: actions.rejectProposals };
    }

    it("names a proposal that can't be read and removes it on a second click", async () => {
      const { actions } = mount({ unreadable: [{ id: "p-9", reason: "unknown variant `onHold`" }] });
      const region = screen.getByRole("region", { name: "Inbox" });
      expect(within(region).getByTitle(/newer gitgud: unknown variant `onHold`/)).toHaveTextContent("Unreadable proposal");
      expect(within(region).queryByRole("button", { name: "Clear" })).toBeNull();

      await fireEvent.click(within(region).getByRole("button", { name: "Remove" }));
      expect(actions.removeUnreadableProposal).not.toHaveBeenCalled();
      await fireEvent.click(within(region).getByRole("button", { name: "Remove?" }));
      expect(actions.removeUnreadableProposal).toHaveBeenCalledWith("p-9");
    });

    it("Ctrl and Shift-click select several; Reject N needs a second click", async () => {
      const { region, row, select, reject } = inbox();

      await fireEvent.click(row("p1"));
      expect(select).toHaveBeenCalledWith("p1");
      await fireEvent.click(row("p3"), { shiftKey: true });
      await fireEvent.click(row("p2"), { ctrlKey: true });
      expect(select).toHaveBeenCalledTimes(1);
      expect(row("p1")).toHaveAttribute("aria-pressed", "true");
      expect(row("p2")).toHaveAttribute("aria-pressed", "false");
      expect(row("p3")).toHaveAttribute("aria-pressed", "true");

      await fireEvent.click(within(region).getByRole("button", { name: "Reject 2" }));
      expect(reject).not.toHaveBeenCalled();
      await fireEvent.click(within(region).getByRole("button", { name: "Reject 2?" }));
      expect(reject).toHaveBeenCalledWith(["p1", "p3"]);
      expect(within(region).queryByRole("button", { name: /^Reject \d/ })).toBeNull();
    });

    it("Ctrl-click adds to the proposal already open", async () => {
      const { region, row } = inbox("p4");

      await fireEvent.click(row("p2"), { ctrlKey: true });

      expect(within(region).getByRole("button", { name: "Reject 2" })).toBeInTheDocument();
      expect(row("p4")).toHaveAttribute("aria-pressed", "true");
    });

    it("Clear rejects every proposal on the second click, and disarms after 3 s", async () => {
      vi.useFakeTimers();
      try {
        const { region, reject } = inbox();

        await fireEvent.click(within(region).getByRole("button", { name: "Clear" }));
        expect(within(region).getByRole("button", { name: "Reject 4?" })).toBeInTheDocument();
        await vi.advanceTimersByTimeAsync(3000);
        await fireEvent.click(within(region).getByRole("button", { name: "Clear" }));
        await fireEvent.click(within(region).getByRole("button", { name: "Reject 4?" }));

        expect(reject).toHaveBeenCalledTimes(1);
        expect(reject).toHaveBeenCalledWith(["p1", "p2", "p3", "p4"]);
      } finally {
        vi.useRealTimers();
      }
    });

    it("Del twice rejects the focused row, or the selection", async () => {
      const { row, reject } = inbox();

      await fireEvent.keyDown(row("p2"), { key: "Delete" });
      expect(reject).not.toHaveBeenCalled();
      await fireEvent.keyDown(row("p2"), { key: "Delete" });
      expect(reject).toHaveBeenCalledWith(["p2"]);

      await fireEvent.click(row("p1"), { ctrlKey: true });
      await fireEvent.click(row("p4"), { ctrlKey: true });
      await fireEvent.keyDown(row("p4"), { key: "Delete" });
      await fireEvent.keyDown(row("p4"), { key: "Delete" });
      expect(reject).toHaveBeenLastCalledWith(["p1", "p4"]);
    });
  });
});
