import { render, screen } from "@testing-library/svelte";
import { describe, expect, it } from "vitest";
import type { Branch, Drift } from "$lib/api";
import { fakeRepoTab } from "$lib/test/repoTab.svelte";
import RepoToolbar from "./RepoToolbar.svelte";

const can = { fetch: true, pull: true, push: true, stash: true, undo: false, redo: false };

const drift: Drift = { short: "84 commits since", title: "", reason: "84 commits were made outside gitgud.", time: null, changes: [], more: 0 };

function show(branch: Partial<Branch>, allowed = can, branchesLoaded = true, hasRemote = true, undoDrift: Drift | null = null) {
  const currentBranch: Branch = { name: "DevMax", current: true, upstream: "origin/DevMax", ahead: 0, behind: 0, ...branch };
  const { context } = fakeRepoTab({
    session: {
      opened: { id: 1, root: "C:/work/playfield" } as never,
      status: { root: "C:/work/playfield", head: { kind: "branch", name: "DevMax" }, entries: [] },
      branchName: "DevMax",
      rebasing: null,
      merging: null,
      busy: false,
      lastAction: "Stage a.txt",
      undoDrift,
      nextRedo: null,
    },
    extras: {
      currentBranch: branchesLoaded ? currentBranch : null,
      branchData: branchesLoaded
        ? {
            local: [currentBranch],
            remotes: hasRemote ? [{ name: "origin", branches: [] }] : [],
            fetched: null,
          }
        : null,
      hasRemote,
    },
    commands: { can: allowed as never },
  });
  render(RepoToolbar, {
    props: {
      path: "C:/work/playfield",
      onopenother: () => {},
    },
    context,
  });
  if (!branchesLoaded) {
    return null;
  }
  return {
    pull: screen.getByRole("button", { name: /^Pull/ }),
    push: screen.getByRole("button", { name: /^(Push|Publish)/ }),
  };
}

describe("RepoToolbar undo button", () => {
  it("names what it undoes", () => {
    show({}, { ...can, undo: true });
    const undo = screen.getByRole("button", { name: /^Undo: Stage a\.txt/ });
    expect(undo).toBeEnabled();
    expect(undo.title).toBe("Undo the last action (Ctrl+Z)");
  });

  it("is greyed with the reason when undoing would lose what happened since", () => {
    show({}, { ...can, undo: true }, true, true, drift);
    const undo = screen.getByRole("button", { name: /^Can't undo: 84 commits since/ });
    expect(undo).toBeDisabled();
    expect(undo.title).toBe(drift.reason);
  });
});

describe("RepoToolbar sync buttons", () => {
  it("draws the branch pill and the sync buttons only once the branches are read, so nothing moves when the counts arrive", () => {
    show({}, can, false);
    expect(screen.getByRole("button", { name: "Open repository…" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /^(Fetch|Pull|Push|Publish|Stash)/ })).toBeNull();
    expect(screen.queryByTitle(/^Current branch/)).toBeNull();
  });

  it("lights nothing when the branch is up to date", () => {
    const { pull, push } = show({})!;
    expect(pull).not.toHaveClass("pri");
    expect(push).not.toHaveClass("pri");
    expect(push).not.toHaveClass("outline");
  });

  it("lights Push with its count when there are commits to push", () => {
    const { pull, push } = show({ ahead: 1 })!;
    expect(push).toHaveClass("pri");
    expect(push).toHaveTextContent("Push1");
    expect(pull).not.toHaveClass("pri");
  });

  it("lights Pull with its count when the upstream has new commits", () => {
    const { pull, push } = show({ behind: 3 })!;
    expect(pull).toHaveClass("pri");
    expect(pull).toHaveTextContent("Pull3");
    expect(push).not.toHaveClass("pri");
  });

  it("lights Pull and outlines Push when the branch has diverged", () => {
    const { pull, push } = show({ ahead: 2, behind: 3 })!;
    expect(pull).toHaveClass("pri");
    expect(push).toHaveClass("outline");
    expect(push).not.toHaveClass("pri");
    expect(push.title).toContain("pull required");
  });

  it("offers a lit Publish for a branch with no upstream", () => {
    const { push } = show({ upstream: null })!;
    expect(push).toHaveTextContent("Publish");
    expect(push).toHaveClass("pri");
  });

  it("doesn't light Publish when there is nowhere to push", () => {
    const { push } = show({ upstream: null }, { ...can, push: false })!;
    expect(push).toHaveTextContent("Publish");
    expect(push).not.toHaveClass("pri");
  });

  it("doesn't light Publish in a repo without a remote", () => {
    const { push } = show({ upstream: null }, can, true, false)!;
    expect(push).not.toHaveClass("pri");
  });

  it("shows ahead / behind in the branch pill too", () => {
    show({ ahead: 2, behind: 3 });
    const pill = screen.getByRole("button", { name: "Current branch: DevMax" });
    expect(pill.title).toContain("tracks origin/DevMax");
    expect(pill).toHaveTextContent(/^DevMax\s*2\s*3$/);
  });

  it("colours the pill's counts only when something is owed: ahead green, behind red", () => {
    show({ ahead: 2, behind: 0 });
    const pill = screen.getByRole("button", { name: "Current branch: DevMax" });
    const [up, down] = pill.querySelectorAll(".ab > span");
    expect(up).toHaveClass("up");
    expect(up).toHaveTextContent("2");
    expect(down).not.toHaveClass("down");
    expect(down).toHaveTextContent("0");
  });
});
