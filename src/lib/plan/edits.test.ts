import { describe, expect, it, vi } from "vitest";
import type { Branch, HistoryPlan, Place, Row } from "$lib/api";
import { cantEdit, HistoryEdits } from "$lib/plan/edits.svelte";
import { RepoSession } from "$lib/repo/session.svelte";
import { mkOpened, repoState } from "$lib/test/fixtures";
import { mockCommands } from "$lib/test/ipc";

const opened = mkOpened({ rows: 3 });
const state = repoState();

const plan: HistoryPlan = {
  branch: "main",
  base: "b".repeat(40),
  baseShort: "bbbbbbb",
  baseSubject: "base",
  commits: [],
  dependents: [],
  pushed: "origin/main",
};

const row = (id: string, tip = false): Row => ({
  id,
  shortId: id.slice(0, 7),
  subject: `subject ${id}`,
  author: "Max",
  time: 0,
  labels: tip ? [{ kind: "branch", name: "main", current: true }] : [],
  wip: false,
  place: "straight",
  parentPlace: "straight",
  after: null,
  faded: false,
  layout: { lane: 0, color: 0, edges: [] } as unknown as Row["layout"],
});

async function setup(handlers: Parameters<typeof mockCommands>[0], branch: Branch | null = null) {
  const calls = mockCommands({ open_repo: () => opened, repo_state: () => state, ...handlers });
  const session = new RepoSession();
  const hooks = { currentBranch: () => branch, closeDetail: vi.fn(), focusGraph: vi.fn() };
  const edits = new HistoryEdits(session, hooks);
  await session.load("C:/work/repo");
  return { session, edits, hooks, calls };
}

describe("cantEdit", () => {
  const at = (place: Place, parentPlace: Place = "elsewhere", tip = false) => ({ ...row("c".repeat(40), tip), place, parentPlace });

  it("says why a commit can't be rewritten", () => {
    expect(cantEdit(at("straight", "straight"), "fixup")).toBeNull();
    expect(cantEdit(at("straight", "first"), "drop")).toBeNull();
    expect(cantEdit(at("straight", "first"), "fixup")).toBe("its parent is the first commit");
    expect(cantEdit(at("straight", "behindMerge"), "fixup")).toBe("a merge is in the way");
    expect(cantEdit(at("first"), "drop")).toBe("first commit");
    expect(cantEdit(at("behindMerge"), "plan")).toBe("a merge is in the way");
    expect(cantEdit(at("elsewhere"), "reword")).toBe("not on the current branch");
  });

  it("the tip can always be reworded", () => {
    expect(cantEdit(at("first", "elsewhere", true), "reword")).toBeNull();
    expect(cantEdit(at("behindMerge", "behindMerge", true), "reword")).toBeNull();
    expect(cantEdit(at("first", "elsewhere", true), "drop")).toBe("first commit");
  });
});

describe("HistoryEdits", () => {
  it("a key on a commit it can't rewrite says why, and runs nothing", async () => {
    const { edits, calls, session } = await setup({});
    await edits.edit({ ...row("r".repeat(40)), place: "first" }, "drop");

    expect(calls.some((c) => c.cmd === "history_edit")).toBe(false);
    expect(session.notice).toBe("Can't drop rrrrrrr: first commit");
  });

  it("opens a plan in place of the detail, previews it, and closes back to the graph", async () => {
    const { edits, hooks, calls } = await setup({ history_plan: () => plan, plan_preview_end: () => null });
    await edits.open("c".repeat(40));
    expect(edits.planning?.plan.branch).toBe("main");
    expect(hooks.closeDetail).toHaveBeenCalled();

    edits.showPreview(4);
    edits.showPreview(5);
    expect(edits.preview).toEqual({ rows: 5, version: 2 });

    edits.close();
    expect(edits.planning).toBeNull();
    expect(edits.preview).toBeNull();
    expect(hooks.focusGraph).toHaveBeenCalled();
    expect(calls.filter((c) => c.cmd === "plan_preview_end")).toEqual([{ cmd: "plan_preview_end", args: { id: opened.id } }]);
  });

  it("rewords the tip inline, other commits through a plan", async () => {
    const { edits } = await setup({ history_plan: () => plan });
    await edits.edit(row("t".repeat(40), true), "reword");
    expect(edits.renaming).toBe("t".repeat(40));

    edits.renaming = null;
    await edits.edit(row("o".repeat(40)), "reword");
    expect(edits.planning?.preset).toEqual({ id: "o".repeat(40), action: "reword" });
  });

  it("drops a commit of a pushed branch and offers the force-push", async () => {
    const { edits, calls, session } = await setup(
      { history_edit: () => opened },
      { name: "main", current: true, upstream: "origin/main", ahead: 0, behind: 0 },
    );
    await edits.edit(row("d".repeat(40)), "drop");
    expect(calls.find((c) => c.cmd === "history_edit")?.args).toEqual({
      id: 1,
      op: { kind: "quickEdit", commit: "d".repeat(40), action: "drop" },
    });
    expect(edits.done).toMatchObject({ branch: "main", before: 1, after: 0, pushed: "origin/main" });
    expect(session.notice).toBe(`Dropped "subject ${"d".repeat(40)}" · Ctrl+Z undoes it`);
  });

  it("a quick edit that stops on a conflict says so, and offers no force-push yet", async () => {
    const rebase = { headName: "main", onto: "b".repeat(40), step: 1, total: 2, conflicts: [] } as never;
    let stopped = false;
    const { edits, session } = await setup(
      {
        history_edit: () => {
          stopped = true;
          return opened;
        },
        repo_state: () => repoState(stopped ? { read: 1, rebase } : {}),
      },
      { name: "main", current: true, upstream: "origin/main", ahead: 0, behind: 0 },
    );
    await edits.edit(row("d".repeat(40)), "drop");
    expect(session.rebasing).toEqual(rebase);
    expect(edits.done).toBeNull();
    expect(session.notice).toBe(`Dropped "subject ${"d".repeat(40)}" stopped on a conflict · resolve it to finish`);
  });

  it("renames the tip by its commit, so Rust can refuse a moved HEAD, and refuses an empty subject", async () => {
    const { edits, calls, session } = await setup({
      commit_detail: () => ({ subject: "old", body: "why" }) as never,
      history_edit: () => opened,
    });
    edits.renaming = "t".repeat(40);
    await edits.rename("  ");
    expect(session.error?.message).toBe("A commit needs a subject");

    edits.renaming = "t".repeat(40);
    await edits.rename("new");
    expect(calls.find((c) => c.cmd === "history_edit")?.args).toEqual({
      id: 1,
      op: { kind: "rewordTip", commit: "t".repeat(40), subject: "new" },
    });
    expect(edits.done).toBeNull();
  });
});
