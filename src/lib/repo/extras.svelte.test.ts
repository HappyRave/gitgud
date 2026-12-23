import { describe, expect, it, vi } from "vitest";
import type { Inbox, RepoRefsExtras, RepoStatusExtras } from "$lib/api";
import { mockCommands } from "$lib/test/ipc";
import { RepoExtras } from "./extras.svelte";
import type { RepoSession } from "./session.svelte";

function refsExtras(over: Partial<RepoRefsExtras> = {}): RepoRefsExtras {
  return {
    unity: null,
    unityError: null,
    branches: null,
    branchError: null,
    stashes: null,
    stashError: null,
    lfs: null,
    lfsError: null,
    tags: [],
    tagsError: null,
    stacks: [],
    stacksError: null,
    worktrees: [],
    worktreesError: null,
    ...over,
  };
}

function statusExtras(over: Partial<RepoStatusExtras> = {}): RepoStatusExtras {
  return {
    changeStats: { staged: [], unstaged: [] },
    changeStatsError: null,
    proposals: { proposals: [], unreadable: [] },
    proposalsError: null,
    ...over,
  };
}

describe("RepoExtras", () => {
  it("loads refs extras and clears meta issues for non-Unity repos", async () => {
    mockCommands({
      repo_refs_extras: () =>
        refsExtras({
          unity: {
            isUnity: false,
            projectRoot: null,
            editorOpen: false,
            editorVersion: null,
            smartMergeConfigured: false,
            smartMergeToolPath: null,
            detectedEditors: [],
          },
          lfs: {
            installed: true,
            version: "3.6.0",
            tracked: true,
            supportsLocks: true,
            locksUnsupportedReason: null,
          },
          tags: [{ name: "v1.0", target: "abc", shortTarget: "abc", annotated: false, message: null, time: 1 }],
          branches: { local: [{ name: "main", current: true, upstream: null, ahead: 0, behind: 0 }], remotes: [], fetched: null },
          stashError: "bad reflog",
        }),
    });

    const extras = new RepoExtras();
    extras.metaIssues = [{ kind: "missingMeta", path: "a.png", detail: "missing" }];
    extras.loadRefsExtras(1);

    await vi.waitFor(() => expect(extras.unityState?.isUnity).toBe(false));
    expect(extras.metaIssues).toEqual([]);
    expect(extras.locksSupported).toBe(true);
    expect(extras.tagList).toHaveLength(1);
    expect(extras.stashError).toBe("bad reflog");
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
    mockCommands({
      repo_status_extras: async () => statusExtras({ proposals: await new Promise((r) => (resolveProposals = r)) }),
    });

    const extras = new RepoExtras();
    const stop = extras.loadStatusExtras(1);
    stop();
    resolveProposals({ proposals: [], unreadable: [{ id: "p-9", reason: "EOF" }] });
    await Promise.resolve();
    expect(extras.unreadableProposals).toEqual([]);
  });

  it("loads unity meta issues separately so flipping isUnity does not re-fetch status extras", async () => {
    const { flushSync } = await import("svelte");
    const { RepoSession } = await import("./session.svelte");
    const { attachRepoEffects } = await import("./extras.svelte");
    let resolveUnity!: (u: import("$lib/api").UnityInfo) => void;
    const calls = mockCommands({
      repo_refs_extras: async () =>
        refsExtras({
          unity: await new Promise((r) => (resolveUnity = r)),
          branches: { local: [], remotes: [], fetched: null },
          stashes: [],
          lfs: { installed: true, version: "3.6.0", tracked: false, supportsLocks: false, locksUnsupportedReason: null },
        }),
      repo_status_extras: () => statusExtras(),
      unity_meta_issues: () => [{ kind: "missingMeta", path: "Assets/a.png", detail: "missing" }],
      staged_reversions: () => [{ commit: "d".repeat(40), shortId: "ddddddd", subject: "tweak", author: "JG", paths: ["a.cs"] }],
    });

    const session = new RepoSession();
    const extras = new RepoExtras();
    const stopEffects = $effect.root(() => {
      attachRepoEffects({
        session,
        extras,
        getActive: () => true,
        getInspector: () => "working",
        getPushed: () => null,
      });
    });
    try {
      flushSync();
      await session.present({
        id: 1,
        root: "C:/work/unity",
        rows: 1,
        graphVersion: 0,
        graphOrder: "date",
        refsMoved: false,
        state: { read: 1, status: { root: "C:/work/unity", head: { kind: "branch", name: "main" }, entries: [] }, merge: null, rebase: null, sequencer: null, undo: null, redo: null },
      });
      flushSync();
      await vi.waitFor(() => expect(calls.filter((c) => c.cmd === "repo_status_extras")).toHaveLength(1));
      expect(calls.filter((c) => c.cmd === "unity_meta_issues")).toHaveLength(0);
      await vi.waitFor(() => expect(extras.reversions.map((r) => r.subject)).toEqual(["tweak"]));

      resolveUnity({
        isUnity: true,
        projectRoot: "C:/work/unity",
        editorOpen: false,
        editorVersion: "6000.0.1f1",
        smartMergeConfigured: true,
        smartMergeToolPath: null,
        detectedEditors: [],
      });
      await vi.waitFor(() => expect(extras.metaIssues).toHaveLength(1));
      expect(calls.filter((c) => c.cmd === "repo_status_extras")).toHaveLength(1);
    } finally {
      stopEffects();
    }
  });
});
