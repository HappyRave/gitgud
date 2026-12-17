import { describe, expect, it } from "vitest";
import type { MergeState, Opened, RepoState } from "$lib/api";
import { Conflicts } from "$lib/merge/conflicts.svelte";
import { RepoSession } from "$lib/repo/session.svelte";
import { mockCommands } from "$lib/test/ipc";

const opened: Opened = { id: 1, root: "C:/work/repo", rows: 1, graphVersion: 0, graphOrder: "date", state: null, refsMoved: false };

const merge = (resolved: boolean[]): MergeState => ({
  theirs: "feature",
  message: "Merge branch 'feature'",
  conflicts: resolved.map((r, i) => ({ path: `f${i}.txt`, kind: "code", lfs: false, resolved: r })),
});

const state = (m: MergeState | null): RepoState => ({
  read: 0,
  status: { root: "C:/work/repo", head: { kind: "branch", name: "main" }, entries: [] },
  merge: m,
  rebase: null,
  sequencer: null,
  undo: null,
  redo: null,
});

async function setup(handlers: Parameters<typeof mockCommands>[0], first: MergeState | null) {
  let current = first;
  const calls = mockCommands({ open_repo: () => opened, repo_state: () => state(current), ...handlers });
  const session = new RepoSession();
  const conflicts = new Conflicts(session);
  await session.load("C:/work/repo");
  return { session, conflicts, calls, set: (m: MergeState | null) => (current = m) };
}

describe("Conflicts", () => {
  it("shows a stopped merge, counts what is left and drafts the backend's message", async () => {
    const { conflicts, calls, set, session } = await setup({ resolve_conflict: () => opened }, merge([false, false]));
    expect(conflicts.view?.theirs).toBe("feature");
    expect(conflicts.left).toBe(2);

    set({ ...merge([true, false]), message: "Merge branch 'feature'\n\nConflicts resolved:\n- f0.txt: keep theirs\n- f1.txt: resolved" });
    expect(await conflicts.resolvePick("f0.txt", "theirs")).toBe(true);
    expect(calls.find((c) => c.cmd === "resolve_conflict")?.args).toEqual({ id: 1, path: "f0.txt", how: { kind: "side", side: "theirs" } });
    expect(session.merging?.conflicts[0].resolved).toBe(true);
    expect(conflicts.left).toBe(1);
    expect(conflicts.draft).toContain("- f0.txt: keep theirs");
  });

  it("reports a resolve that fails", async () => {
    const { conflicts, session } = await setup(
      {
        resolve_conflict: () => {
          throw "index.lock exists";
        },
      },
      merge([false]),
    );
    expect(await conflicts.resolvePick("f0.txt", "theirs")).toBe(false);
    expect(session.error?.message).toContain("index.lock exists");
  });

  it("commits only once everything is resolved, with the edited message", async () => {
    const { conflicts, calls, set, session } = await setup({ repo_merge_op: () => opened }, merge([false]));
    conflicts.commit();
    expect(calls.some((c) => c.cmd === "repo_merge_op")).toBe(false);

    set(merge([true]));
    await session.present(opened);
    conflicts.messageEdit = "Merge feature, keeping ours";
    conflicts.commit();
    await new Promise((r) => setTimeout(r));
    expect(calls.find((c) => c.cmd === "repo_merge_op")?.args).toEqual({
      id: 1,
      op: { kind: "mergeCommit", message: "Merge feature, keeping ours" },
    });
  });

  it("keeps an edited message while the merge stays resolved, and drops it when a conflict comes back", async () => {
    const { conflicts } = await setup({}, merge([false]));
    conflicts.messageEdit = "edited";

    conflicts.beforeShow(opened, state(merge([true])));
    expect(conflicts.messageEdit).toBe("edited");

    conflicts.beforeShow(opened, state(merge([false])));
    expect(conflicts.messageEdit).toBeNull();

    conflicts.messageEdit = "edited";
    conflicts.beforeShow(opened, state(null));
    expect(conflicts.messageEdit).toBeNull();
  });
});
