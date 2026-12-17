import { describe, expect, it, vi } from "vitest";
import type { Inbox } from "$lib/api";
import { mockCommands } from "$lib/test/ipc";
import { RepoExtras } from "./extras.svelte";
import type { RepoSession } from "./session.svelte";

describe("RepoExtras", () => {
  it("loads refs extras and clears meta issues for non-Unity repos", async () => {
    mockCommands({
      unity_info: () => ({
        isUnity: false,
        projectRoot: null,
        editorOpen: false,
        editorVersion: null,
        smartMergeConfigured: false,
        smartMergeToolPath: null,
        detectedEditors: [],
      }),
      lfs_info: () => ({
        installed: true,
        version: "3.6.0",
        tracked: true,
        supportsLocks: true,
        locksUnsupportedReason: null,
      }),
      tags: () => [{ name: "v1.0", target: "abc", shortTarget: "abc", annotated: false, message: null, time: 1 }],
      branch_stacks: () => [],
      worktrees_list: () => [],
      branches: () => ({ local: [{ name: "main", current: true, upstream: null, ahead: 0, behind: 0 }], remotes: [], fetched: null }),
      stashes: () => {
        throw "bad reflog";
      },
    });

    const extras = new RepoExtras();
    extras.metaIssues = [{ kind: "missingMeta", path: "a.png", detail: "missing" }];
    extras.loadRefsExtras(1);

    await vi.waitFor(() => expect(extras.unityState?.isUnity).toBe(false));
    expect(extras.metaIssues).toEqual([]);
    expect(extras.locksSupported).toBe(true);
    expect(extras.tagList).toHaveLength(1);
    await vi.waitFor(() => expect(extras.stashError).toBe("bad reflog"));
    expect(extras.currentBranch?.name).toBe("main");
  });

  it("says why the faded still-on-origin rows went, rather than dropping them without a word", async () => {
    mockCommands({ stale_origin_commits: () => Promise.reject(new Error("origin/main not found")) });
    const session = { current: (id: number) => id === 1, reportError: vi.fn() } as unknown as RepoSession;

    const extras = new RepoExtras();
    extras.staleOriginIds = new Set(["abc"]);
    extras.loadStaleOrigin(1, "origin/main", session, () => "origin/main");

    await vi.waitFor(() => expect(session.reportError).toHaveBeenCalled());
    expect(extras.staleOriginIds.size).toBe(0);
  });

  it("drops stale proposals responses after cleanup", async () => {
    let resolveProposals!: (v: Inbox) => void;
    mockCommands({ proposals_list: () => new Promise((r) => (resolveProposals = r)) });

    const extras = new RepoExtras();
    const stop = extras.loadStatusExtras(1, false);
    stop();
    resolveProposals({ proposals: [], unreadable: [{ id: "p-9", reason: "EOF" }] });
    await Promise.resolve();
    expect(extras.unreadableProposals).toEqual([]);
  });
});
