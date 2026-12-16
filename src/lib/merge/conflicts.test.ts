import { describe, expect, it } from "vitest";
import type { MergeState, Opened, RepoState } from "$lib/api";
import { Conflicts } from "$lib/merge/conflicts.svelte";
import { RepoSession } from "$lib/repo/session.svelte";
import { mockCommands } from "$lib/test/ipc";

const opened: Opened = { id: 1, root: "C:/work/repo", rows: 1, graphVersion: 0 };

const merge = (resolved: boolean[]): MergeState => ({
  theirs: "feature",
  message: "Merge branch 'feature'",
  conflicts: resolved.map((r, i) => ({ path: `f${i}.txt`, kind: "code", resolved: r })),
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
  it("shows a stopped merge, counts what is left and writes the summary into the message", async () => {
    const { conflicts, set, session } = await setup({ resolve_side: () => opened }, merge([false, false]));
    expect(conflicts.view?.theirs).toBe("feature");
    expect(conflicts.left).toBe(2);

    set(merge([true, false]));
    expect(await conflicts.resolvePick("f0.txt", "theirs")).toBe(true);
    expect(conflicts.how.get("f0.txt")).toBe("take theirs");
    expect(session.merging?.conflicts[0].resolved).toBe(true);
    expect(conflicts.left).toBe(1);
  });

  it("takes the pick back when the resolve fails", async () => {
    const { conflicts } = await setup(
      {
        resolve_side: () => {
          throw "index.lock exists";
        },
      },
      merge([false]),
    );
    conflicts.how.set("f0.txt", "keep yours");
    expect(await conflicts.resolvePick("f0.txt", "theirs")).toBe(false);
    expect(conflicts.how.get("f0.txt")).toBe("keep yours");
  });

  it("commits only once everything is resolved, with the edited message", async () => {
    const { conflicts, calls, set, session } = await setup({ merge_commit: () => opened }, merge([false]));
    conflicts.commit();
    expect(calls.some((c) => c.cmd === "merge_commit")).toBe(false);

    set(merge([true]));
    await session.present(opened);
    conflicts.messageEdit = "Merge feature, keeping ours";
    conflicts.commit();
    await new Promise((r) => setTimeout(r));
    expect(calls.find((c) => c.cmd === "merge_commit")?.args).toEqual({ id: 1, message: "Merge feature, keeping ours" });
  });

  it("starts a different stop, or another repo, with fresh picks", async () => {
    const { conflicts } = await setup({}, merge([false]));
    conflicts.how.set("f0.txt", "keep yours");
    conflicts.messageEdit = "edited";

    conflicts.beforeShow(opened, state(merge([true])));
    expect(conflicts.how.size).toBe(1);
    expect(conflicts.messageEdit).toBe("edited");

    conflicts.beforeShow(opened, state(merge([false])));
    expect(conflicts.messageEdit).toBeNull();

    conflicts.beforeShow(opened, state(null));
    expect(conflicts.how.size).toBe(0);
  });
});
