import { fireEvent, render, screen, within } from "@testing-library/svelte";
import { describe, expect, it, vi } from "vitest";
import type { Branches, ProposalSummary } from "$lib/api";
import { mockCommands } from "$lib/test/ipc";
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

function setup(props: { busy?: boolean; oplogOpen?: boolean; stopped?: string } = {}) {
  const calls = mockCommands({ branches: () => DATA, stashes: () => [] });
  const oncheckout = vi.fn();
  const onmerge = vi.fn();
  const onrebase = vi.fn();
  const onoplog = vi.fn();
  const view = render(Sidebar, { repoId: 4, revision: 0, oncheckout, onmerge, onrebase, onoplog, ...props });
  return { calls, oncheckout, onmerge, onrebase, onoplog, view };
}

const branchRows = () =>
  within(screen.getByRole("region", { name: "Branches" }))
    .getAllByRole("button")
    .map((b) => b.textContent);

describe("Sidebar", () => {
  it("shows branches in folders with the current one ticked and ahead / behind", async () => {
    const { calls } = setup();
    await screen.findByText("stack");

    expect(branchRows()).toEqual(["master1", "conflict/", "ours", "feature/", "stack3 2"]);
    expect(screen.getByRole("button", { current: true }).querySelectorAll(".icon")).toHaveLength(2);
    expect(calls).toEqual([
      { cmd: "branches", args: { id: 4 } },
      { cmd: "stashes", args: { id: 4 } },
    ]);
  });

  it("folds a folder", async () => {
    setup();
    await fireEvent.click(await screen.findByRole("button", { name: /feature\// }));

    expect(branchRows()).toEqual(["master1", "conflict/", "ours", "feature/"]);
    expect(screen.getByRole("button", { name: /feature\// })).toHaveAttribute("aria-expanded", "false");
  });

  it("double-click or Enter checks out; the current branch can't be", async () => {
    const { oncheckout } = setup();
    await screen.findByText("stack");

    await fireEvent.dblClick(screen.getByRole("button", { name: /stack/ }));
    await fireEvent.keyDown(screen.getByRole("button", { name: /ours/ }), { key: "Enter" });
    await fireEvent.dblClick(screen.getByRole("button", { name: /master/ }));

    expect(oncheckout.mock.calls).toEqual([["feature/stack"], ["conflict/ours"]]);
  });

  it("opens a remote to list its branches", async () => {
    setup();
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
    const { onoplog } = setup({ oplogOpen: true });

    await fireEvent.click(screen.getByRole("button", { name: "Op log" }));

    expect(onoplog).toHaveBeenCalled();
    expect(screen.getByRole("button", { name: "Op log" })).toHaveAttribute("aria-pressed", "true");
  });

  it("shows Working copy with change count when onworking is provided", async () => {
    mockCommands({ branches: () => DATA, stashes: () => [] });
    const onworking = vi.fn();
    render(Sidebar, {
      repoId: 4,
      revision: 0,
      workingOpen: false,
      changesCount: 3,
      onworking,
      oncheckout: vi.fn(),
      onmerge: vi.fn(),
      onrebase: vi.fn(),
      onoplog: vi.fn(),
    });
    const btn = await screen.findByRole("button", { name: "Working copy" });
    expect(btn).toHaveTextContent("3");
    expect(btn).toHaveAttribute("aria-pressed", "false");

    await fireEvent.click(btn);
    expect(onworking).toHaveBeenCalledTimes(1);
  });

  it("reloads with the revision", async () => {
    const { calls, view } = setup();
    await screen.findByText("stack");

    await view.rerender({ repoId: 4, revision: 1, oncheckout: vi.fn(), onmerge: vi.fn(), onrebase: vi.fn(), onoplog: vi.fn() });

    await vi.waitFor(() => expect(calls.filter((c) => c.cmd === "branches")).toHaveLength(2));
  });

  it("right-click on a branch offers check out, merge into and rebase onto it", async () => {
    const { oncheckout, onmerge, onrebase } = setup();
    await screen.findByText("stack");

    await fireEvent.contextMenu(screen.getByRole("button", { name: /stack/ }), { clientX: 30, clientY: 40 });
    const items = screen.getAllByRole("menuitem").map((i) => i.textContent?.trim());
    expect(items).toEqual([
      "Check out Dbl-click",
      "Merge into master…",
      "Rebase master onto it…",
    ]);
    expect(screen.getByRole("menu", { name: "feature/stack" })).toBeInTheDocument();

    await fireEvent.click(screen.getByRole("menuitem", { name: /Merge/ }));
    expect(onmerge).toHaveBeenCalledWith("feature/stack");
    expect(screen.queryByRole("menu")).toBeNull();
    expect(oncheckout).not.toHaveBeenCalled();

    await fireEvent.contextMenu(screen.getByRole("button", { name: /stack/ }), { clientX: 30, clientY: 40 });
    await fireEvent.click(screen.getByRole("menuitem", { name: /Rebase/ }));
    expect(onrebase).toHaveBeenCalledWith("feature/stack");
  });

  it("compares a branch with the current one when asked", async () => {
    mockCommands({ branches: () => DATA, stashes: () => [] });
    const oncompare = vi.fn();
    render(Sidebar, { repoId: 4, revision: 0, oncheckout: vi.fn(), onmerge: vi.fn(), onrebase: vi.fn(), onoplog: vi.fn(), oncompare });
    await screen.findByText("stack");

    await fireEvent.contextMenu(screen.getByRole("button", { name: /stack/ }), { clientX: 30, clientY: 40 });
    await fireEvent.click(screen.getByRole("menuitem", { name: "Compare with master" }));
    expect(oncompare).toHaveBeenCalledWith("feature/stack");
  });

  it("offers merge on remote branches, and Esc closes the menu", async () => {
    const { onmerge } = setup();
    const remotes = await screen.findByRole("region", { name: "Remotes" });
    await fireEvent.click(await within(remotes).findByRole("button", { name: /origin/ }));

    await fireEvent.contextMenu(within(remotes).getByRole("button", { name: "stack" }));
    expect(screen.getAllByRole("menuitem").map((i) => i.textContent?.trim())).toEqual([
      "Merge into master…",
      "Rebase master onto it…",
    ]);
    await fireEvent.keyDown(window, { key: "Escape" });

    expect(screen.queryByRole("menu")).toBeNull();
    expect(onmerge).not.toHaveBeenCalled();
  });

  it("during a merge: no checkout, merge disabled", async () => {
    const { oncheckout } = setup({ stopped: "a merge is in progress" });
    await screen.findByText("stack");

    await fireEvent.dblClick(screen.getByRole("button", { name: /stack/ }));
    await fireEvent.contextMenu(screen.getByRole("button", { name: /stack/ }));

    expect(oncheckout).not.toHaveBeenCalled();
    for (const item of screen.getAllByRole("menuitem")) {
      expect(item).toBeDisabled();
    }
  });

  it("during a merge: a remote branch can't be deleted either", async () => {
    mockCommands({ branches: () => DATA, stashes: () => [] });
    render(Sidebar, { repoId: 4, revision: 0, stopped: "a merge is in progress", ondeletebranch: vi.fn() });
    const remotes = screen.getByRole("region", { name: "Remotes" });
    await fireEvent.click(await within(remotes).findByRole("button", { name: /origin/ }));
    await fireEvent.contextMenu(within(remotes).getByText("stack"));

    expect(screen.getByRole("menuitem", { name: /Delete/ })).toBeDisabled();
  });

  it("wires + button, F2/Delete keys, upstream, remote checkout, and PR links", async () => {
    const oncreatebranch = vi.fn();
    const onrenamebranch = vi.fn();
    const ondeletebranch = vi.fn();
    const onsetupstream = vi.fn();
    const oncheckoutremote = vi.fn();
    const onopenpr = vi.fn();
    mockCommands({
      branches: () => ({
        local: [
          { name: "master", current: true, upstream: "origin/master", ahead: 1, behind: 0 },
          { name: "feature/stack", current: false, upstream: null, ahead: 0, behind: 0 },
        ],
        remotes: [{ name: "origin", branches: ["origin/master", "origin/feature/stack"] }],
        fetched: null,
      }),
      stashes: () => [],
    });
    render(Sidebar, {
      repoId: 4,
      revision: 0,
      oncheckout: vi.fn(),
      onmerge: vi.fn(),
      onrebase: vi.fn(),
      onoplog: vi.fn(),
      oncreatebranch,
      onrenamebranch,
      ondeletebranch,
      onsetupstream,
      oncheckoutremote,
      onopenpr,
    });
    await screen.findByText("stack");

    await fireEvent.click(screen.getByRole("button", { name: "New branch" }));
    expect(oncreatebranch).toHaveBeenCalledWith();

    const stackBtn = screen.getByRole("button", { name: /stack/ });
    await fireEvent.keyDown(stackBtn, { key: "F2" });
    expect(onrenamebranch).toHaveBeenCalledWith("feature/stack");
    await fireEvent.keyDown(stackBtn, { key: "Delete" });
    expect(ondeletebranch).toHaveBeenCalledWith("feature/stack");
    await fireEvent.keyDown(screen.getByRole("button", { name: /master/ }), { key: "Delete" });
    expect(ondeletebranch).toHaveBeenCalledTimes(1);

    await fireEvent.contextMenu(stackBtn);
    await fireEvent.click(screen.getByRole("menuitem", { name: "Set upstream origin/feature/stack" }));
    expect(onsetupstream).toHaveBeenCalledWith("feature/stack", "origin/feature/stack");

    await fireEvent.contextMenu(screen.getByRole("button", { name: /master/ }));
    await fireEvent.click(screen.getByRole("menuitem", { name: "Unset upstream origin/master" }));
    expect(onsetupstream).toHaveBeenCalledWith("master", null);

    await fireEvent.contextMenu(stackBtn);
    await fireEvent.click(screen.getByRole("menuitem", { name: "Open pull request" }));
    expect(onopenpr).toHaveBeenCalledWith("feature/stack");

    const remotes = screen.getByRole("region", { name: "Remotes" });
    await fireEvent.click(within(remotes).getByRole("button", { name: /origin/ }));
    const remoteBranch = within(remotes).getByRole("button", { name: "stack" });
    await fireEvent.contextMenu(remoteBranch);
    await fireEvent.click(screen.getByRole("menuitem", { name: "Check out…" }));
    expect(oncheckoutremote).toHaveBeenCalledWith("origin/feature/stack");

    await fireEvent.contextMenu(remoteBranch);
    await fireEvent.click(screen.getByRole("menuitem", { name: "Delete on origin…" }));
    expect(ondeletebranch).toHaveBeenCalledWith("feature/stack", "origin");
  });

  it("doesn't offer another branch that ends with the same name as upstream", async () => {
    mockCommands({
      branches: () => ({
        ...DATA,
        local: [{ name: "stack", current: false, upstream: null, ahead: 0, behind: 0 }],
      }),
      stashes: () => [],
    });
    render(Sidebar, { repoId: 4, revision: 0, onsetupstream: vi.fn() });

    await fireEvent.contextMenu(await screen.findByRole("button", { name: /stack/ }));

    expect(screen.queryByRole("menuitem", { name: /Set upstream/ })).toBeNull();
  });

  it("says when the stashes can't be read, and reads them again on Retry", async () => {
    let broken = true;
    mockCommands({
      branches: () => DATA,
      stashes: () => {
        if (broken) {
          throw "bad reflog";
        }
        return [];
      },
    });
    render(Sidebar, { repoId: 4, revision: 0 });

    const section = await screen.findByRole("region", { name: "Stashes" });
    expect(within(section).getByRole("alert")).toHaveTextContent("bad reflog");
    broken = false;
    await fireEvent.click(within(section).getByRole("button", { name: "Retry" }));
    await vi.waitFor(() => expect(screen.queryByRole("region", { name: "Stashes" })).toBeNull());
  });

  it("shows stashes section and handles select, pop, apply and drop", async () => {
    const onstashselect = vi.fn();
    const onstashpop = vi.fn();
    const onstashapply = vi.fn();
    const onstashdrop = vi.fn();
    mockCommands({
      branches: () => DATA,
      stashes: () => [{ index: 0, shortId: "stash@{0}", id: "s0".repeat(20), parentId: "b0".repeat(20), baseId: "b0".repeat(20), branch: "master", message: "WIP lighting", time: 1_700_000_000 }],
    });
    render(Sidebar, {
      repoId: 4,
      revision: 0,
      oncheckout: vi.fn(),
      onmerge: vi.fn(),
      onrebase: vi.fn(),
      onoplog: vi.fn(),
      onstashselect,
      onstashpop,
      onstashapply,
      onstashdrop,
    });

    const stashes = await screen.findByRole("region", { name: "Stashes" });
    const row = within(stashes).getByRole("button", { name: /WIP lighting/ });
    await fireEvent.click(row);
    expect(onstashselect).toHaveBeenCalledWith(0);

    await fireEvent.contextMenu(row);
    await fireEvent.click(screen.getByRole("menuitem", { name: "Pop" }));
    expect(onstashpop).toHaveBeenCalledWith(0);

    await fireEvent.contextMenu(row);
    await fireEvent.click(screen.getByRole("menuitem", { name: "Apply, and keep it" }));
    expect(onstashapply).toHaveBeenCalledWith(0);

    await fireEvent.contextMenu(row);
    await fireEvent.click(screen.getByRole("menuitem", { name: "Drop" }));
    expect(onstashdrop).toHaveBeenCalledWith(0);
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
    });

    function inbox(selectedProposal: string | null = null) {
      mockCommands({ branches: () => DATA, stashes: () => [] });
      const onselectproposal = vi.fn();
      const onrejectproposals = vi.fn();
      render(Sidebar, {
        repoId: 4,
        revision: 0,
        oncheckout: vi.fn(),
        onmerge: vi.fn(),
        onrebase: vi.fn(),
        onoplog: vi.fn(),
        proposals: ["p1", "p2", "p3", "p4"].map(proposal),
        selectedProposal,
        onselectproposal,
        onrejectproposals,
      });
      const region = screen.getByRole("region", { name: "Inbox" });
      const row = (id: string) => within(region).getByRole("button", { name: new RegExp(`wip ${id}`) });
      return { region, row, onselectproposal, onrejectproposals };
    }

    it("names a proposal that can't be read and removes it on a second click", async () => {
      mockCommands({ branches: () => DATA, stashes: () => [] });
      const onremoveunreadable = vi.fn();
      render(Sidebar, {
        repoId: 4,
        revision: 0,
        oncheckout: vi.fn(),
        onmerge: vi.fn(),
        onrebase: vi.fn(),
        onoplog: vi.fn(),
        unreadable: [{ id: "p-9", reason: "unknown variant `onHold`" }],
        onremoveunreadable,
      });
      const region = screen.getByRole("region", { name: "Inbox" });
      expect(within(region).getByTitle(/newer gitgud: unknown variant `onHold`/)).toHaveTextContent("Unreadable proposal");
      expect(within(region).queryByRole("button", { name: "Clear" })).toBeNull();

      await fireEvent.click(within(region).getByRole("button", { name: "Remove" }));
      expect(onremoveunreadable).not.toHaveBeenCalled();
      await fireEvent.click(within(region).getByRole("button", { name: "Remove?" }));
      expect(onremoveunreadable).toHaveBeenCalledWith("p-9");
    });

    it("Ctrl and Shift-click select several; Reject N needs a second click", async () => {
      const { region, row, onselectproposal, onrejectproposals } = inbox();

      await fireEvent.click(row("p1"));
      expect(onselectproposal).toHaveBeenCalledWith("p1");
      await fireEvent.click(row("p3"), { shiftKey: true });
      await fireEvent.click(row("p2"), { ctrlKey: true });
      expect(onselectproposal).toHaveBeenCalledTimes(1);
      expect(row("p1")).toHaveAttribute("aria-pressed", "true");
      expect(row("p2")).toHaveAttribute("aria-pressed", "false");
      expect(row("p3")).toHaveAttribute("aria-pressed", "true");

      await fireEvent.click(within(region).getByRole("button", { name: "Reject 2" }));
      expect(onrejectproposals).not.toHaveBeenCalled();
      await fireEvent.click(within(region).getByRole("button", { name: "Reject 2?" }));
      expect(onrejectproposals).toHaveBeenCalledWith(["p1", "p3"]);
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
        const { region, onrejectproposals } = inbox();

        await fireEvent.click(within(region).getByRole("button", { name: "Clear" }));
        expect(within(region).getByRole("button", { name: "Reject 4?" })).toBeInTheDocument();
        await vi.advanceTimersByTimeAsync(3000);
        await fireEvent.click(within(region).getByRole("button", { name: "Clear" }));
        await fireEvent.click(within(region).getByRole("button", { name: "Reject 4?" }));

        expect(onrejectproposals).toHaveBeenCalledTimes(1);
        expect(onrejectproposals).toHaveBeenCalledWith(["p1", "p2", "p3", "p4"]);
      } finally {
        vi.useRealTimers();
      }
    });

    it("Del twice rejects the focused row, or the selection", async () => {
      const { row, onrejectproposals } = inbox();

      await fireEvent.keyDown(row("p2"), { key: "Delete" });
      expect(onrejectproposals).not.toHaveBeenCalled();
      await fireEvent.keyDown(row("p2"), { key: "Delete" });
      expect(onrejectproposals).toHaveBeenCalledWith(["p2"]);

      await fireEvent.click(row("p1"), { ctrlKey: true });
      await fireEvent.click(row("p4"), { ctrlKey: true });
      await fireEvent.keyDown(row("p4"), { key: "Delete" });
      await fireEvent.keyDown(row("p4"), { key: "Delete" });
      expect(onrejectproposals).toHaveBeenLastCalledWith(["p1", "p4"]);
    });
  });
});
