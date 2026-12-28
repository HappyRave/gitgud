import { describe, expect, it } from "vitest";
import {
  closeRepo,
  commit,
  gitInfo,
  graphRows,
  launchPath,
  openRepo,
  pickFolder,
  refreshRepo,
  repoState,
  stage,
  unstage,
} from "./api";
import { mockCommands, takeUnmocked } from "./test/ipc";

describe("gitInfo", () => {
  it("calls git_info and returns its result", async () => {
    const calls = mockCommands({ git_info: () => ({ path: "C:/git/git.exe", version: "2.56.1", source: "system" }) });

    await expect(gitInfo()).resolves.toEqual({ path: "C:/git/git.exe", version: "2.56.1", source: "system" });
    expect(calls.map((c) => c.cmd)).toEqual(["git_info"]);
  });

  it("rejects with the Rust error message", async () => {
    mockCommands({
      git_info: () => {
        throw "git was not found on PATH";
      },
    });

    await expect(gitInfo()).rejects.toThrow("git was not found on PATH");
  });
});

describe("repo commands", () => {
  it("send their arguments under the names Rust expects", async () => {
    const opened = { id: 3, root: "C:/r", rows: 10, graphVersion: 0, graphOrder: "date" as const, state: null, refsMoved: false };
    const calls = mockCommands({
      open_repo: () => opened,
      repo_state: () => ({
        read: 1,
        status: { root: "C:/r", head: { kind: "branch", name: "main" }, entries: [] },
        statusPending: false,
        merge: null,
        rebase: null,
        sequencer: null,
        undo: null,
        undoDrift: null,
        redo: null,
      }),
      graph_rows: () => [],
      refresh_repo: () => opened,
      worktree_mutate: () => opened,
      commit: () => opened,
      close_repo: () => null,
    });

    await expect(openRepo("C:/r")).resolves.toEqual(opened);
    await repoState(3);
    await graphRows(3, 200, 100);
    await refreshRepo(3);
    await stage(3, ["a b.txt"]);
    await unstage(3, ["a b.txt"]);
    await commit(3, "msg\n\nbody");
    await closeRepo(3);

    expect(calls).toEqual([
      { cmd: "open_repo", args: { path: "C:/r" } },
      { cmd: "repo_state", args: { id: 3 } },
      { cmd: "graph_rows", args: { id: 3, start: 200, count: 100 } },
      { cmd: "refresh_repo", args: { id: 3 } },
      { cmd: "worktree_mutate", args: { id: 3, action: { kind: "stage", paths: ["a b.txt"] } } },
      { cmd: "worktree_mutate", args: { id: 3, action: { kind: "unstage", paths: ["a b.txt"] } } },
      { cmd: "commit", args: { id: 3, message: "msg\n\nbody" } },
      { cmd: "close_repo", args: { id: 3 } },
    ]);
  });
});

describe("launchPath", () => {
  it("returns null when no repo was given", async () => {
    mockCommands({ launch_path: () => null });

    await expect(launchPath()).resolves.toBeNull();
  });
});

describe("pickFolder", () => {
  it("opens a directory picker and returns the choice", async () => {
    const calls = mockCommands({ "plugin:dialog|open": () => "C:/r" });

    await expect(pickFolder()).resolves.toBe("C:/r");
    expect(calls[0].args).toMatchObject({ options: { directory: true, title: "Open repository" } });
  });
});

describe("mockCommands", () => {
  it("rejects a command nobody mocked, and remembers it for the harness to fail the test", async () => {
    mockCommands({});

    await expect(gitInfo()).rejects.toThrow("unmocked command: git_info");
    // Taken here, else the harness fails this test for it.
    expect(takeUnmocked()).toEqual(["git_info"]);
  });
});
