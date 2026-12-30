import { describe, expect, it, vi } from "vitest";
import type { OverlapFile, Reversion, StashEntry } from "$lib/api";
import { type LaneFacts, laneNotices, stagedReversions } from "./notices";

const overlap = (path: string, trunk = false): OverlapFile => ({
  path,
  risk: "wontMerge",
  on: trunk ? "origin/main" : "origin/feature",
  trunk,
  authors: ["Ada"],
  commits: 1,
  newest: 1,
  newestCommit: "c1",
  dirty: true,
});
const reversion = (commit: string, paths: string[]): Reversion => ({ commit, shortId: commit, subject: "Tune", author: "Ada", paths });
const STASH: StashEntry = { index: 0, id: "s", shortId: "s", message: "", branch: "dev", time: 1, parentId: "p" };

const calls = () => ({ showReversions: vi.fn(), lock: vi.fn(), showOverlap: vi.fn(), showStash: vi.fn(), popStash: vi.fn() });
const QUIET: LaneFacts = { reversions: [], risky: [], pullAfterCommit: false, lockable: null, metaIssues: [], left: null, busy: false };

describe("laneNotices", () => {
  it("says nothing when there is nothing to say", () => {
    expect(laneNotices(QUIET, calls())).toEqual([]);
  });

  it("puts the most urgent first", () => {
    const facts: LaneFacts = {
      ...QUIET,
      reversions: [reversion("r1", ["a.txt"])],
      risky: [overlap("b.unity")],
      lockable: "c.png",
      metaIssues: [{ kind: "missingMeta", path: "d.png", detail: "d.png has no .meta" }],
      left: { stash: STASH, to: "main" },
    };
    expect(laneNotices(facts, calls()).map((n) => n.id)).toEqual(["reversions", "lock", "meta:missingMeta:d.png", "overlap", "left"]);
  });

  it("tells of the pull to come instead of the overlap, unless only the main branch has it", () => {
    const pull = { ...QUIET, pullAfterCommit: true };
    expect(laneNotices({ ...pull, risky: [overlap("A/b.unity")] }, calls())).toMatchObject([
      { id: "pull", strong: "Will pull origin/feature", text: "after this commit (1 file)." },
    ]);
    expect(laneNotices({ ...pull, risky: [overlap("b.unity", true)] }, calls())).toEqual([]);
  });

  it("hands each action what it is about, and waits while a write runs", () => {
    const did = calls();
    const [undone, lock, left] = laneNotices(
      { ...QUIET, reversions: [reversion("r1", ["a"]), reversion("r2", ["b"])], lockable: "c.png", left: { stash: STASH, to: "main" }, busy: true },
      did,
    );
    expect(undone.text).toBe(`2 staged files revert "Tune" (Ada) and 1 more commit`);
    undone.actions![0].run();
    expect(did.showReversions).toHaveBeenCalledWith(["a", "b"], "r1");
    expect(lock.actions![0].disabled).toBe(true);
    lock.actions![0].run();
    expect(did.lock).toHaveBeenCalledWith("c.png");
    expect(left.actions!.map((a) => a.disabled)).toEqual([undefined, true]);
    left.actions![1].run();
    expect(did.popStash).toHaveBeenCalledWith(STASH);
  });
});

it("a reversion goes once its files have left the index", () => {
  const all = [reversion("r1", ["a", "b"]), reversion("r2", ["c"])];
  expect(stagedReversions(all, new Set(["b"]))).toEqual([reversion("r1", ["b"])]);
});
