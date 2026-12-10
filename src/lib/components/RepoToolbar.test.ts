import { render, screen } from "@testing-library/svelte";
import { describe, expect, it } from "vitest";
import type { Branch } from "$lib/api";
import RepoToolbar from "./RepoToolbar.svelte";

const can = { fetch: true, pull: true, push: true, stash: true, undo: false, redo: false };

function show(branch: Partial<Branch>, allowed = can) {
  const currentBranch: Branch = { name: "DevMax", current: true, upstream: "origin/DevMax", ahead: 0, behind: 0, ...branch };
  render(RepoToolbar, {
    path: "C:/work/playfield",
    root: "C:/work/playfield",
    status: { root: "C:/work/playfield", head: { kind: "branch", name: "DevMax" }, entries: [] },
    branchName: "DevMax",
    currentBranch,
    rebasing: null,
    merging: false,
    can: allowed,
    busy: false,
    lastAction: null,
    nextRedo: null,
    onopenother: () => {},
  });
  return {
    pull: screen.getByRole("button", { name: /^Pull/ }),
    push: screen.getByRole("button", { name: /^(Push|Publish)/ }),
  };
}

describe("RepoToolbar sync buttons", () => {
  it("lights nothing when the branch is up to date", () => {
    const { pull, push } = show({});
    expect(pull).not.toHaveClass("go");
    expect(push).not.toHaveClass("go");
    expect(push).not.toHaveClass("then");
  });

  it("lights Push with its count when there are commits to push", () => {
    const { pull, push } = show({ ahead: 1 });
    expect(push).toHaveClass("go");
    expect(push).toHaveTextContent("Push1");
    expect(pull).not.toHaveClass("go");
  });

  it("lights Pull with its count when the upstream has new commits", () => {
    const { pull, push } = show({ behind: 3 });
    expect(pull).toHaveClass("go");
    expect(pull).toHaveTextContent("Pull3");
    expect(push).not.toHaveClass("go");
  });

  it("lights Pull and outlines Push when the branch has diverged", () => {
    const { pull, push } = show({ ahead: 2, behind: 3 });
    expect(pull).toHaveClass("go");
    expect(push).toHaveClass("then");
    expect(push).not.toHaveClass("go");
    expect(push.title).toContain("pull first");
  });

  it("offers a lit Publish for a branch with no upstream", () => {
    const { push } = show({ upstream: null });
    expect(push).toHaveTextContent("Publish");
    expect(push).toHaveClass("go");
  });

  it("doesn't light Publish when there is nowhere to push", () => {
    const { push } = show({ upstream: null }, { ...can, push: false });
    expect(push).toHaveTextContent("Publish");
    expect(push).not.toHaveClass("go");
  });

  it("no longer repeats ahead / behind in the branch pill", () => {
    show({ ahead: 2, behind: 3 });
    const pill = screen.getByTitle("Current branch: DevMax · tracks origin/DevMax");
    expect(pill).toHaveTextContent(/^DevMax$/);
  });
});
