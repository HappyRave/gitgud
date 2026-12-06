import { describe, expect, it, vi } from "vitest";
import { mockCommands } from "$lib/test/ipc";
import { RepoExtras } from "./extras.svelte";
import { RepoSession } from "./session.svelte";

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
        trackedPatterns: ["*.png"],
        supportsLocks: true,
        locksUnsupportedReason: null,
      }),
      tags: () => [{ name: "v1.0", target: "abc", shortTarget: "abc", annotated: false, message: null, time: 1 }],
      branch_stacks: () => [],
      worktrees_list: () => [],
    });

    const extras = new RepoExtras();
    extras.metaIssues = [{ kind: "missingMeta", path: "a.png", detail: "missing" }];
    extras.loadRefsExtras(1);

    await vi.waitFor(() => expect(extras.unityState?.isUnity).toBe(false));
    expect(extras.metaIssues).toEqual([]);
    expect(extras.locksSupported).toBe(true);
    expect(extras.tagList).toHaveLength(1);
  });

  it("drops stale proposals responses after cleanup and refreshes locks safely", async () => {
    let resolveProposals!: (v: []) => void;
    mockCommands({
      proposals_list: () => new Promise((r) => (resolveProposals = r)),
      lfs_locks: () => [{ id: "1", path: "a.png", owner: "Ada", lockedAt: "now", ours: true }],
    });

    const extras = new RepoExtras();
    const stop = extras.loadStatusExtras(1, false);
    stop();
    resolveProposals([]);
    await Promise.resolve();
    expect(extras.proposalList).toEqual([]);

    const session = new RepoSession({ before: () => {}, after: () => {} });
    vi.spyOn(session, "current").mockReturnValue(true);
    extras.refreshLocks(1, session);
    await vi.waitFor(() => expect(extras.refreshingLocks).toBe(false));
    expect(extras.locks).toHaveLength(1);
  });
});
