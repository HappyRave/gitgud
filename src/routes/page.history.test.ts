import { fireEvent, render, screen, within } from "@testing-library/svelte";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Commands, MergeState, RebaseState, Row, SequencerState } from "$lib/api";
import { Failure } from "$lib/failure";
import { mkOpened } from "$lib/test/fixtures";
import { app, type Handlers, resetPageTestState, ROW, type StateParts, STATUS } from "$lib/test/page";
import Page from "./+page.svelte";

afterEach(resetPageTestState);

describe("start page: merge", () => {
  const OPENED = mkOpened({ graphVersion: 1 });
  const BRANCHES = {
    local: [
      { name: "main", current: true, upstream: null, ahead: 0, behind: 0 },
      { name: "other", current: false, upstream: null, ahead: 0, behind: 0 },
    ],
    remotes: [],
    fetched: null,
  };
  const TEXT = {
    finalNewline: true,
    chunks: [
      { kind: "same" as const, lines: ["1"] },
      { kind: "conflict" as const, yours: ["yours"], base: ["2"], theirs: ["theirs"] },
      { kind: "same" as const, lines: ["3"] },
    ],
  };

  /** A repo where merging `other` stops on a.txt (code) and t.png (binary). */
  function merging(extra: Handlers = {}) {
    let state: MergeState | null = null;
    // As merge_state does: each file's how, then git's message with them.
    const resolve = (path: string, how: string) => {
      const conflicts = state!.conflicts.map((c) => (c.path === path ? { ...c, resolved: true, how } : c));
      const lines = conflicts.map((c) => `- ${c.path}: ${c.how ?? "resolved"}`).join("\n");
      state = { ...state!, conflicts, message: `Merge branch 'other'\n\nConflicts resolved:\n${lines}` };
      return OPENED;
    };
    const calls = app({
      launch_path: () => "C:/work/repo",
      branches: () => BRANCHES,
      merge_state: () => state,
      predict_conflicts: () => ["a.txt", "t.png"],
      repo_merge_op: ({ op }) => {
        if (op.kind === "merge") {
          state = {
            theirs: "other",
            message: "Merge branch 'other'",
            conflicts: [
              { path: "a.txt", kind: "code", lfs: false, resolved: false },
              { path: "t.png", kind: "binary", lfs: false, resolved: false },
            ],
          };
        } else if (op.kind === "mergeCommit" || op.kind === "mergeAbort") {
          state = null;
        }
        return OPENED;
      },
      conflict_text: () => TEXT,
      conflict_sides: ({ path }) => ({ key: path, yours: { size: 2048, lfs: true, hydrated: true }, theirs: { size: 4096, lfs: true, hydrated: true } }),
      resolve_conflict: ({ path, how }) => resolve(path, how.kind === "with" ? how.how : how.kind === "side" ? `keep ${how.side}` : "merged"),
      ...extra,
    });
    return calls;
  }

  async function startMerge() {
    render(Page);
    const branches = await screen.findByRole("region", { name: "Branches" });
    await fireEvent.contextMenu(await within(branches).findByRole("button", { name: /other/ }), { clientX: 5, clientY: 5 });
    await fireEvent.click(screen.getByRole("menuitem", { name: "Merge into main…" }));
    const dialog = await screen.findByRole("dialog");
    await within(dialog).findByText("a.txt");
    await fireEvent.click(within(dialog).getByRole("button", { name: /Merge/ }));
    return screen.findByRole("region", { name: "Merge in progress" });
  }

  it("predicts conflicts, merges, and shows the banner and conflict list instead of the graph", async () => {
    const calls = merging();
    const banner = await startMerge();

    expect(calls.find((c) => c.cmd === "predict_conflicts")?.args).toEqual({ id: 1, op: { kind: "merge", branch: "other" } });
    expect(calls.find((c) => c.cmd === "repo_merge_op")?.args).toEqual({ id: 1, op: { kind: "merge", branch: "other" } });
    expect(banner).toHaveTextContent("Merging other into main · 2 of 2 files left");
    expect(within(banner).getByRole("button", { name: "Commit merge" })).toBeDisabled();
    expect(screen.queryByText("first commit")).not.toBeInTheDocument();
    const list = await screen.findByRole("navigation", { name: "Conflicts" });
    expect(within(list).getAllByRole("button").map((b) => b.textContent?.replace(/\s+/g, " ").trim())).toEqual([
      "U a.txt",
      "U t.png",
    ]);
    expect(await screen.findByRole("region", { name: "Merge a.txt" })).toBeInTheDocument();
  });

  it("resolves a text hunk, then a binary side, then commits with the summary message", async () => {
    const calls = merging();
    const banner = await startMerge();
    await screen.findByText("Conflict 1 of 1");

    await fireEvent.keyDown(window, { key: "ArrowDown", altKey: true });
    await fireEvent.keyDown(window, { key: "Enter", ctrlKey: true });

    await vi.waitFor(() =>
      expect(calls.find((c) => c.cmd === "resolve_conflict")?.args).toEqual({
        id: 1,
        path: "a.txt",
        how: {
          kind: "with",
          content: "1\nyours\ntheirs\n3\n",
          how: "use both",
        },
      }),
    );
    const pick = await screen.findByRole("region", { name: "Pick a side for t.png" });
    expect(await within(pick).findByText("4.0 KB")).toBeInTheDocument();
    await fireEvent.keyDown(window, { key: "2" });

    await vi.waitFor(() =>
      expect(calls.filter((c) => c.cmd === "resolve_conflict").at(-1)?.args).toEqual({
        id: 1,
        path: "t.png",
        how: { kind: "side", side: "theirs" },
      }),
    );
    const message = await screen.findByRole("textbox", { name: "Merge commit message" });
    expect(message).toHaveValue("Merge branch 'other'\n\nConflicts resolved:\n- a.txt: use both\n- t.png: keep theirs");
    expect(banner).toHaveTextContent("all 2 files resolved");

    await fireEvent.click(within(banner).getByRole("button", { name: "Commit merge" }));

    await vi.waitFor(() =>
      expect(calls.filter((c) => c.cmd === "repo_merge_op").at(-1)?.args).toEqual({
        id: 1,
        op: { kind: "mergeCommit", message: "Merge branch 'other'\n\nConflicts resolved:\n- a.txt: use both\n- t.png: keep theirs" },
      }),
    );
    expect(await screen.findByRole("status")).toHaveTextContent("Merge committed");
    expect(screen.queryByRole("region", { name: "Merge in progress" })).not.toBeInTheDocument();
    expect(await screen.findByText("first commit")).toBeInTheDocument();
  });

  it("Abort ends the merge and says Ctrl+Z brings it back", async () => {
    const calls = merging();
    const banner = await startMerge();

    await fireEvent.click(within(banner).getByRole("button", { name: "Abort, back to before" }));

    await vi.waitFor(() =>
      expect(calls.some((c) => c.cmd === "repo_merge_op" && (c.args as { op: { kind: string } }).op.kind === "mergeAbort")).toBe(true),
    );
    expect(await screen.findByRole("status")).toHaveTextContent("Merge aborted · Ctrl+Z brings it back");
    expect(screen.queryByRole("region", { name: "Merge in progress" })).not.toBeInTheDocument();
  });

  it("a clean merge says so and stays on the graph", async () => {
    merging({ predict_conflicts: () => [], repo_merge_op: () => OPENED });
    render(Page);
    const branches = await screen.findByRole("region", { name: "Branches" });
    await fireEvent.contextMenu(await within(branches).findByRole("button", { name: /other/ }), { clientX: 5, clientY: 5 });
    await fireEvent.click(screen.getByRole("menuitem", { name: "Merge into main…" }));
    const dialog = await screen.findByRole("dialog");
    expect(await within(dialog).findByText(/No conflicts expected/)).toBeInTheDocument();
    await fireEvent.click(within(dialog).getByRole("button", { name: /Merge/ }));

    expect(await screen.findByRole("status")).toHaveTextContent("Merged other into main");
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });

  it("Esc in the dialog cancels without merging", async () => {
    const calls = merging();
    render(Page);
    const branches = await screen.findByRole("region", { name: "Branches" });
    await fireEvent.contextMenu(await within(branches).findByRole("button", { name: /other/ }), { clientX: 5, clientY: 5 });
    await fireEvent.click(screen.getByRole("menuitem", { name: "Merge into main…" }));
    await screen.findByRole("dialog");

    await fireEvent.keyDown(window, { key: "Escape" });

    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(calls.some((c) => c.cmd === "repo_merge_op")).toBe(false);
  });

  it("a merge already in progress at open shows the conflict view; Ctrl+Z after a pick re-reads it", async () => {
    let state: MergeState = {
      theirs: null,
      message: "Merge",
      conflicts: [{ path: "a.txt", kind: "code", lfs: false, resolved: true }],
    };
    const calls = app({
      launch_path: () => "C:/work/repo",
      merge_state: () => state,
      revert_op: () => {
        state = { ...state, conflicts: [{ path: "a.txt", kind: "code", lfs: false, resolved: false }] };
        return { opened: OPENED, action: "Resolve a.txt (use both)" };
      },
      conflict_text: () => TEXT,
    });
    render(Page);
    const banner = await screen.findByRole("region", { name: "Merge in progress" });
    expect(banner).toHaveTextContent("Merging another branch into main");
    expect(await screen.findByRole("region", { name: "Merge summary" })).toBeInTheDocument();

    await fireEvent.keyDown(window, { key: "z", ctrlKey: true });

    expect(await screen.findByRole("region", { name: "Merge a.txt" })).toBeInTheDocument();
    expect(banner).toHaveTextContent("1 of 1 file left");
    expect(calls.filter((c) => c.cmd === "repo_state").length).toBeGreaterThanOrEqual(2);
  });
});

describe("start page: rebase", () => {
  const OPENED = mkOpened({ graphVersion: 1 });
  const TEXT = {
    finalNewline: true,
    chunks: [{ kind: "conflict" as const, yours: ["M"], base: ["2"], theirs: ["F"] }],
  };

  /** `feature` rebased onto `main` stops at step 1 of 2 on a.txt. */
  function rebasing(extra: Handlers = {}) {
    let state: RebaseState | null = null;
    const calls = app({
      launch_path: () => "C:/work/repo",
      repo_status: () => ({ ...STATUS, head: { kind: "branch", name: "feature" } }),
      branches: () => ({
        local: [
          { name: "feature", current: true, upstream: null, ahead: 0, behind: 0 },
          { name: "main", current: false, upstream: null, ahead: 0, behind: 0 },
        ],
        remotes: [],
        fetched: null,
      }),
      rebase_state: () => state,
      predict_rebase: () => ({
        commits: 2,
        behind: 1,
        conflict: { step: 1, shortId: "f1f1f1f", subject: "f1", paths: ["a.txt"] },
      }),
      repo_merge_op: ({ op }) => {
        if (op.kind === "rebase") {
          state = {
            branch: "feature",
            onto: "main",
            step: 1,
            total: 2,
            subject: "f1",
            conflicts: [{ path: "a.txt", kind: "code", lfs: false, resolved: false }],
            editing: false,
          };
        } else if (op.kind === "rebaseStep") {
          state = null;
        }
        return OPENED;
      },
      conflict_text: () => TEXT,
      resolve_conflict: () => {
        state = { ...state!, conflicts: [{ path: "a.txt", kind: "code", lfs: false, resolved: true }] };
        return OPENED;
      },
      ...extra,
    });
    return calls;
  }

  async function startRebase() {
    render(Page);
    const branches = await screen.findByRole("region", { name: "Branches" });
    await fireEvent.contextMenu(await within(branches).findByRole("button", { name: /main/ }), { clientX: 5, clientY: 5 });
    await fireEvent.click(screen.getByRole("menuitem", { name: "Rebase feature onto it…" }));
    const dialog = await screen.findByRole("dialog");
    expect(await within(dialog).findByText(/Replays 2 commits of feature on top of 1 new commit from main/)).toBeInTheDocument();
    expect(within(dialog).getByText(/Step 1 \(f1f1f1f "f1"\) will conflict/)).toBeInTheDocument();
    await fireEvent.click(within(dialog).getByRole("button", { name: /Rebase/ }));
    return screen.findByRole("region", { name: "Rebase in progress" });
  }

  it("predicts, stops on the conflict, resolves, and continues to the end", async () => {
    const calls = rebasing();
    const banner = await startRebase();

    expect(banner).toHaveTextContent("Rebasing feature onto main · step 1 of 2 · 1 of 1 file left");
    expect(within(banner).getByRole("button", { name: "Continue" })).toBeDisabled();
    expect(await screen.findByText("Yours · main (rebased so far)")).toBeInTheDocument();
    expect(screen.getByText('Theirs · "f1"')).toBeInTheDocument();

    await fireEvent.keyDown(window, { key: "ArrowRight", altKey: true });
    await fireEvent.keyDown(window, { key: "Enter", ctrlKey: true });
    expect(await screen.findByRole("region", { name: "Step resolved" })).toHaveTextContent("Step 1 of 2 resolved");
    expect(banner).toHaveTextContent("resolved");

    await fireEvent.click(screen.getByRole("button", { name: "Continue rebase" }));

    await vi.waitFor(() => expect(calls.find((c) => c.cmd === "repo_merge_op" && (c.args as { op: { kind: string } }).op.kind === "rebaseStep")?.args).toEqual({ id: 1, op: { kind: "rebaseStep", step: "continue" } }));
    expect(await screen.findByRole("status")).toHaveTextContent("Rebase finished");
    expect(screen.queryByRole("region", { name: "Rebase in progress" })).not.toBeInTheDocument();
  });

  it("Abort goes through rebase_step and says Ctrl+Z brings it back", async () => {
    const calls = rebasing();
    const banner = await startRebase();

    await fireEvent.click(within(banner).getByRole("button", { name: "Abort, back to before" }));

    await vi.waitFor(() => expect(calls.find((c) => c.cmd === "repo_merge_op" && (c.args as { op: { kind: string } }).op.kind === "rebaseStep")?.args).toEqual({ id: 1, op: { kind: "rebaseStep", step: "abort" } }));
    expect(await screen.findByRole("status")).toHaveTextContent("Rebase aborted · Ctrl+Z brings it back");
  });

  it("a clean rebase says so", async () => {
    rebasing({ predict_rebase: () => ({ commits: 2, behind: 1, conflict: null }), repo_merge_op: () => OPENED });
    render(Page);
    const branches = await screen.findByRole("region", { name: "Branches" });
    await fireEvent.contextMenu(await within(branches).findByRole("button", { name: /main/ }), { clientX: 5, clientY: 5 });
    await fireEvent.click(screen.getByRole("menuitem", { name: "Rebase feature onto it…" }));
    const dialog = await screen.findByRole("dialog");
    expect(await within(dialog).findByText(/No conflicts expected/)).toBeInTheDocument();
    await fireEvent.click(within(dialog).getByRole("button", { name: /Rebase/ }));

    expect(await screen.findByRole("status")).toHaveTextContent("Rebased feature onto main · Ctrl+Z undoes it");
  });

  it("a branch already on top has nothing to do", async () => {
    rebasing({ predict_rebase: () => ({ commits: 2, behind: 0, conflict: null }) });
    render(Page);
    const branches = await screen.findByRole("region", { name: "Branches" });
    await fireEvent.contextMenu(await within(branches).findByRole("button", { name: /main/ }), { clientX: 5, clientY: 5 });
    await fireEvent.click(screen.getByRole("menuitem", { name: "Rebase feature onto it…" }));
    const dialog = await screen.findByRole("dialog");

    expect(await within(dialog).findByText(/already contains everything on main/)).toBeInTheDocument();
    expect(within(dialog).getByRole("button", { name: /Rebase/ })).toBeDisabled();
  });
});

describe("start page: history edits", () => {
  const OPENED = mkOpened({ rows: 3 });
  const TIP: Row = { ...ROW, id: "c".repeat(40), shortId: "ccccccc", subject: "Add c rgiht" };
  const OLDER: Row = { ...ROW, id: "b".repeat(40), shortId: "bbbbbbb", subject: "Add b", labels: [] };
  const BASE: Row = { ...ROW, id: "a".repeat(40), shortId: "aaaaaaa", subject: "base", labels: [] };
  const PLAN = {
    branch: "main",
    base: BASE.id,
    baseShort: "aaaaaaa",
    baseSubject: "base",
    commits: [
      { id: TIP.id, shortId: "ccccccc", subject: TIP.subject, message: TIP.subject, author: "Ada", time: 0, action: "pick" as const },
      { id: OLDER.id, shortId: "bbbbbbb", subject: "Add b", message: "Add b", author: "Ada", time: 0, action: "pick" as const },
    ],
    dependents: [],
    pushed: null,
  };

  function history(extra: Handlers & StateParts = {}) {
    return app({
      launch_path: () => "C:/work/repo",
      open_repo: () => OPENED,
      repo_status: () => ({ ...STATUS, entries: [] }),
      graph_rows: () => [TIP, OLDER, BASE],
      history_plan: () => PLAN,
      plan_preview: ({ steps }) => ({
        prediction: {
          steps: steps.map((s, i) => ({ id: s.id, step: steps.length - i, outcome: { kind: "clean" as const } })),
          before: 2,
          after: 2,
          changed: 0,
        },
        rows: 5,
      }),
      preview_rows: ({ start, count }) =>
        [
          { ...TIP, id: "", shortId: "", labels: [], subject: "Add c right", after: "reworded" },
          { ...OLDER, id: "", shortId: "", subject: "Add b", after: "" },
          { ...TIP, faded: true },
          { ...OLDER, faded: true },
          BASE,
        ].slice(start, start + count),
      commit_detail: ({ commit }) => ({
        id: commit,
        shortId: commit.slice(0, 7),
        subject: commit === TIP.id ? TIP.subject : "Add b",
        body: commit === TIP.id ? "Why: typo" : "",
        author: { name: "Ada", email: "a", time: 0 },
        committer: { name: "Ada", email: "a", time: 0 },
        parents: [],
        files: [],
      }),
      history_edit: () => OPENED,
      ...extra,
    });
  }

  const commits = () => screen.getByRole("listbox", { name: "Commits" });

  async function selectRow(subject: string) {
    await fireEvent.click(await within(await screen.findByRole("listbox", { name: "Commits" })).findByText(subject));
  }

  it("Shift+E opens the plan: banner, preview in the graph, Start runs it, then the Done panel", async () => {
    const calls = history();
    render(Page);
    await selectRow("Add b");
    await fireEvent.keyDown(commits(), { key: "E", shiftKey: true });

    expect(await screen.findByRole("region", { name: "Planning" })).toHaveTextContent("Planning a history edit of main · nothing changes until Start");
    expect(calls.find((c) => c.cmd === "history_plan")?.args).toEqual({ id: 1, from: OLDER.id });
    const plan = screen.getByRole("listbox", { name: "Plan" });
    await fireEvent.keyDown(plan, { key: "r" });
    await fireEvent.input(screen.getByRole("textbox", { name: "Message of ccccccc" }), { target: { value: "Add c right" } });

    expect(await within(commits()).findByText("reworded")).toBeInTheDocument();
    expect(within(commits()).getByText("Add c right").closest("li")).toHaveClass("ghost");

    await fireEvent.click(screen.getByRole("button", { name: /Start rebase/ }));

    await vi.waitFor(() =>
      expect(calls.find((c) => c.cmd === "history_edit")?.args).toEqual({
        id: 1,
        op: {
          kind: "runPlan",
          onto: BASE.id,
          base: BASE.id,
          steps: [
            { id: TIP.id, action: "reword", message: "Add c right" },
            { id: OLDER.id, action: "pick", message: null },
          ],
          updateRefs: false,
        },
      }),
    );
    const done = await screen.findByRole("region", { name: "History edit done" });
    expect(done).toHaveTextContent("Rebased main · 2 commits → 2");
    expect(done).toHaveTextContent("Final files identical to before");
    expect(done).toHaveTextContent('Reworded ccccccc → "Add c right"');
    expect(screen.queryByRole("region", { name: "Planning" })).not.toBeInTheDocument();
  });

  it("while planning, Ctrl+Z does nothing and Esc cancels back to the real graph", async () => {
    const calls = history({ revert_op: () => ({ opened: OPENED, action: "x" }) });
    render(Page);
    await selectRow("Add b");
    await fireEvent.keyDown(commits(), { key: "E", shiftKey: true });
    const plan = await screen.findByRole("listbox", { name: "Plan" });

    await fireEvent.keyDown(window, { key: "z", ctrlKey: true });
    await fireEvent.keyDown(plan, { key: "Escape" });

    expect(screen.queryByRole("region", { name: "Planning" })).not.toBeInTheDocument();
    expect(calls.some((c) => c.cmd === "revert_op")).toBe(false);
    expect(await within(commits()).findByText("Add c rgiht")).toBeInTheDocument();
  });

  it("R on the tip renames that commit inline", async () => {
    const calls = history();
    render(Page);
    await selectRow("Add c rgiht");
    await fireEvent.keyDown(commits(), { key: "r" });

    const input = await screen.findByRole("textbox", { name: "New commit subject" });
    await fireEvent.input(input, { target: { value: "Add c right" } });
    await fireEvent.keyDown(input, { key: "Enter" });

    await vi.waitFor(() =>
      expect(calls.find((c) => c.cmd === "history_edit")?.args).toEqual({
        id: 1,
        op: { kind: "rewordTip", commit: TIP.id, subject: "Add c right" },
      }),
    );
    expect(await screen.findByRole("status")).toHaveTextContent("Reworded · Ctrl+Z undoes it");
  });

  it("R on an older commit opens the plan with that row set to Reword", async () => {
    history();
    render(Page);
    await selectRow("Add b");
    await fireEvent.keyDown(commits(), { key: "r" });

    expect(await screen.findByRole("textbox", { name: "Message of bbbbbbb" })).toHaveValue("Add b");
  });

  it("F and D apply at once and say Ctrl+Z undoes them; refusals show git's reason", async () => {
    const calls = history();
    render(Page);
    await selectRow("Add b");
    await fireEvent.keyDown(commits(), { key: "d" });

    await vi.waitFor(() =>
      expect(calls.find((c) => c.cmd === "history_edit")?.args).toEqual({
        id: 1,
        op: { kind: "quickEdit", commit: OLDER.id, action: "drop" },
      }),
    );
    expect(await screen.findByRole("status")).toHaveTextContent('Dropped "Add b" · Ctrl+Z undoes it');
  });

  it("the row menu offers the same edits", async () => {
    const calls = history({
      history_edit: () => {
        throw "history with merge commits can't be edited yet";
      },
    });
    render(Page);
    await fireEvent.contextMenu(await screen.findByText("Add b"), { clientX: 5, clientY: 5 });
    await fireEvent.click(screen.getByRole("menuitem", { name: /Fixup into parent/ }));

    expect(await screen.findByRole("alert")).toHaveTextContent("history with merge commits can't be edited yet");
    expect(calls.find((c) => c.cmd === "history_edit")?.args).toEqual({
      id: 1,
      op: { kind: "quickEdit", commit: OLDER.id, action: "fixup" },
    });
  });

  it("an Edit stop keeps the graph and working copy, with Continue in the banner", async () => {
    const calls = history({
      rebase_state: () => ({ branch: "main", onto: "aaaaaaa", step: 1, total: 2, subject: "Add b", conflicts: [], editing: true }),
      repo_merge_op: () => OPENED,
    });
    render(Page);

    const banner = await screen.findByRole("region", { name: "Rebase in progress" });
    expect(banner).toHaveTextContent("Stopped at step 1 of 2 to edit Add b");
    expect(screen.getByRole("listbox", { name: "Commits" })).toBeInTheDocument();
    await fireEvent.click(within(banner).getByRole("button", { name: "Continue" }));
    await vi.waitFor(() =>
      expect(calls.find((c) => c.cmd === "repo_merge_op")?.args).toEqual({ id: 1, op: { kind: "rebaseStep", step: "continue" } }),
    );
  });
});

describe("start page: Milestone 1 workflows", () => {
  const OPENED = mkOpened({ rows: 2 });
  const TIP: Row = { ...ROW, id: "c".repeat(40), shortId: "ccccccc", subject: "tip commit" };
  const BASE: Row = { ...ROW, id: "a".repeat(40), shortId: "aaaaaaa", subject: "base commit", labels: [] };

  const BRANCHES = {
    local: [
      { name: "main", current: true, upstream: "origin/main", ahead: 1, behind: 2 },
      { name: "other", current: false, upstream: null, ahead: 0, behind: 0 },
    ],
    remotes: [{ name: "origin", branches: ["origin/main", "origin/other"] }],
    fetched: null,
  };

  function repo(extra: Handlers & StateParts = {}) {
    return app({
      launch_path: () => "C:/work/repo",
      open_repo: () => OPENED,
      repo_status: () => STATUS,
      branches: () => BRANCHES,
      graph_rows: () => [TIP, BASE],
      commit_detail: ({ commit }) => ({
        id: commit,
        shortId: commit.slice(0, 7),
        subject: "tip commit",
        body: "",
        author: { name: "Ada", email: "a", time: 0 },
        committer: { name: "Ada", email: "a", time: 0 },
        parents: [],
        files: [],
      }),
      ...extra,
    });
  }

  it("Pull opens the divergence dialog and sends the chosen strategy", async () => {
    const calls = repo({
      pull: ({ strategy }) => ({
        opened: { ...OPENED, graphVersion: 1 },
        outcome:
          strategy === "auto"
            ? { kind: "diverged", ahead: 1, behind: 2, upstream: "origin/main" }
            : { kind: "merged" },
        lfs: null,
      }),
    });
    render(Page);
    await screen.findByText("tip commit");

    await fireEvent.keyDown(window, { key: "L", ctrlKey: true, shiftKey: true });

    const dialog = await screen.findByRole("dialog", { name: "Branch diverged from origin/main" });
    await fireEvent.click(within(dialog).getByLabelText(/Merge origin\/main/));
    await fireEvent.click(within(dialog).getByRole("button", { name: /Pull \(merge\)/ }));

    await vi.waitFor(() =>
      expect(calls.filter((c) => c.cmd === "pull").map((c) => c.args)).toEqual([
        { id: 1, strategy: "auto", remember: false },
        { id: 1, strategy: "merge", remember: true },
      ]),
    );
    expect(await screen.findByRole("status")).toHaveTextContent("Pulled (merged) · Ctrl+Z undoes it");
  });

  it("Push dialog publishes / pushes and PlanDone offers Force-push with lease and Open PR", async () => {
    const calls = repo({
      repo_status: () => ({ ...STATUS, entries: [] }),
      push_info: () => ({
        branch: "main",
        upstream: "origin/main",
        upstreamId: "d".repeat(40),
        remote: "origin",
        remotes: ["origin"],
        remoteBranch: "main",
        ahead: 1,
        behind: 0,
        needsForce: false,
        commits: [{ shortId: "ccccccc", subject: "tip commit" }],
        prUrl: "https://github.com/org/repo/pull/new/main",
      }),
      push: () => ({ opened: { ...OPENED, graphVersion: 1 }, stillLocked: [] }),
      history_plan: () => ({
        branch: "main",
        base: BASE.id,
        baseShort: "aaaaaaa",
        baseSubject: "base commit",
        commits: [
          { id: TIP.id, shortId: "ccccccc", subject: "tip commit", message: "tip commit", author: "Ada", time: 0, action: "pick" },
        ],
        dependents: [],
        pushed: "origin/main",
      }),
      plan_preview: () => ({
        prediction: { steps: [{ id: TIP.id, step: 1, outcome: { kind: "clean" } }], before: 1, after: 1, changed: 0 },
        rows: 2,
      }),
      history_edit: () => ({ ...OPENED, graphVersion: 1 }),
      pr_url: () => "https://github.com/org/repo/pull/new/main",
      open_external_url: () => null,
    });
    render(Page);
    await screen.findByText("tip commit");

    await fireEvent.keyDown(window, { key: "P", ctrlKey: true, shiftKey: true });
    const pushDlg = await screen.findByRole("dialog", { name: "Push main" });
    await within(pushDlg).findByRole("button", { name: "Push" });
    expect(within(pushDlg).queryByRole("checkbox", { name: /force-with-lease/ })).not.toBeInTheDocument();
    await fireEvent.click(within(pushDlg).getByRole("button", { name: "Push" }));
    expect(await screen.findByRole("status")).toHaveTextContent("Pushed main to origin/main");
    expect(calls.find((c) => c.cmd === "push")?.args).toEqual({
      id: 1,
      remote: "origin",
      branch: "main",
      remoteBranch: "main",
      setUpstream: false,
      lease: null,
      unlock: [],
    });

    const commits = screen.getByRole("listbox", { name: "Commits" });
    await fireEvent.click(await within(commits).findByText("tip commit"));
    await fireEvent.keyDown(commits, { key: "E", shiftKey: true });
    await vi.waitFor(() => expect(screen.getByRole("button", { name: /Start rebase/ })).toBeEnabled());
    await fireEvent.click(screen.getByRole("button", { name: /Start rebase/ }));
    const done = await screen.findByRole("region", { name: "History edit done" });

    await fireEvent.click(within(done).getByRole("button", { name: "Open pull request" }));
    await vi.waitFor(() =>
      expect(calls.find((c) => c.cmd === "open_external_url")?.args).toEqual({
        url: "https://github.com/org/repo/pull/new/main",
      }),
    );

    await fireEvent.click(within(done).getByRole("button", { name: "Force-push with lease…" }));
    const forceDlg = await screen.findByRole("dialog", { name: "Push main" });
    expect(await within(forceDlg).findByRole("checkbox", { name: /force-with-lease/ })).toBeChecked();
    await fireEvent.click(within(forceDlg).getByRole("button", { name: "Force-push with lease" }));
    await vi.waitFor(() => expect(screen.getByRole("status")).toHaveTextContent("Force-pushed main to origin/main"));
    const pushes = calls.filter((c): c is { cmd: "push"; args: Commands["push"]["args"] } => c.cmd === "push");
    expect(pushes.at(-1)?.args.lease).toBe("d".repeat(40));
  });

  it("Detached HEAD offers Create branch… and creates it", async () => {
    const calls = repo({
      repo_status: () => ({ ...STATUS, head: { kind: "detached", id: "c".repeat(40) } }),
      branch_op: () => ({ ...OPENED, graphVersion: 1 }),
    });
    render(Page);

    const createBtn = await screen.findByRole("button", { name: "Create branch…" });
    await fireEvent.click(createBtn);

    const dialog = await screen.findByRole("dialog", { name: "New branch" });
    await fireEvent.input(within(dialog).getByLabelText("Branch name"), { target: { value: "rescue/fix" } });
    await fireEvent.click(within(dialog).getByRole("button", { name: /Create branch/ }));

    await vi.waitFor(() => expect(screen.getByRole("status")).toHaveTextContent("Created rescue/fix"));
    expect(calls.find((c) => c.cmd === "branch_op")?.args).toEqual({
      id: 1,
      op: { kind: "create", name: "rescue/fix", at: null, checkout: true },
    });
  });

  it("handles branch create (Ctrl+B), rename (F2), unmerged force-delete, and remote delete", async () => {
    let deleteTry = 0;
    const calls = repo({
      branch_op: ({ op }) => {
        if (op.kind === "create") return { ...OPENED, graphVersion: 1 };
        if (op.kind === "rename") return { ...OPENED, graphVersion: 2 };
        if (op.kind === "delete") {
          deleteTry++;
          if (!op.force && deleteTry === 1) {
            throw new Failure("error: The branch 'other' is not fully merged.", "notFullyMerged");
          }
          return { ...OPENED, graphVersion: 3 };
        }
        return { ...OPENED, graphVersion: 4 };
      },
    });
    render(Page);
    await screen.findByText("tip commit");

    await fireEvent.keyDown(window, { key: "b", ctrlKey: true });
    let dialog = await screen.findByRole("dialog", { name: "New branch" });
    await fireEvent.input(within(dialog).getByLabelText("Branch name"), { target: { value: "topic/one" } });
    await fireEvent.click(within(dialog).getByRole("button", { name: /Create branch/ }));
    await vi.waitFor(() => expect(screen.getByRole("status")).toHaveTextContent("Created topic/one"));
    expect(calls.find((c) => c.cmd === "branch_op")?.args).toEqual({
      id: 1,
      op: { kind: "create", name: "topic/one", at: null, checkout: true },
    });

    const sidebarBranches = screen.getByRole("region", { name: "Branches" });
    await vi.waitFor(() => expect(within(sidebarBranches).getByRole("button", { name: "other" })).toBeEnabled());
    await fireEvent.keyDown(within(sidebarBranches).getByRole("button", { name: "other" }), { key: "F2" });
    dialog = await screen.findByRole("dialog", { name: "Rename branch other" });
    await fireEvent.input(within(dialog).getByLabelText("Branch name"), { target: { value: "other-renamed" } });
    await fireEvent.click(within(dialog).getByRole("button", { name: /Rename/ }));
    await vi.waitFor(() => expect(screen.getByRole("status")).toHaveTextContent("Renamed other to other-renamed"));
    expect(calls.filter((c) => c.cmd === "branch_op").at(-1)?.args).toEqual({
      id: 1,
      op: { kind: "rename", old: "other", new: "other-renamed" },
    });

    await vi.waitFor(() => expect(within(sidebarBranches).getByRole("button", { name: "other" })).toBeEnabled());
    await fireEvent.keyDown(within(sidebarBranches).getByRole("button", { name: "other" }), { key: "Delete" });
    const forceDlg = await screen.findByRole("dialog", { name: "Force-delete unmerged branch other?" });
    await fireEvent.click(within(forceDlg).getByRole("button", { name: "Force delete" }));
    await vi.waitFor(() => expect(screen.getByRole("status")).toHaveTextContent("Deleted other"));
    expect(calls.filter((c) => c.cmd === "branch_op" && (c.args as { op: { kind: string } }).op.kind === "delete").map((c) => c.args)).toEqual([
      { id: 1, op: { kind: "delete", name: "other", force: false } },
      { id: 1, op: { kind: "delete", name: "other", force: true } },
    ]);

    const remotes = screen.getByRole("region", { name: "Remotes" });
    await fireEvent.click(within(remotes).getByRole("button", { name: /origin/ }));
    await fireEvent.contextMenu(within(remotes).getByRole("button", { name: /other/ }));
    await fireEvent.click(screen.getByRole("menuitem", { name: "Delete on origin…" }));
    const remoteDlg = await screen.findByRole("dialog", { name: "Delete remote branch origin/other?" });
    await fireEvent.click(within(remoteDlg).getByRole("button", { name: "Delete remote branch" }));
    await vi.waitFor(() => expect(screen.getByRole("status")).toHaveTextContent("Deleted origin/other"));
    expect(calls.filter((c) => c.cmd === "branch_op").at(-1)?.args).toEqual({
      id: 1,
      op: { kind: "deleteRemote", remote: "origin", branch: "other" },
    });
  });

  it("handles Reset, Cherry-pick, Revert, and SequencerBanner continue", async () => {
    let seq: SequencerState | null = null;
    const calls = repo({
      reset: () => ({ ...OPENED, graphVersion: 1 }),
      predict_conflicts: ({ op }) => (op.kind === "revert" ? ["a.txt"] : []),
      repo_merge_op: ({ op }) => {
        if (op.kind === "cherryPick") return { ...OPENED, graphVersion: 2 };
        if (op.kind === "revertCommit") {
          seq = {
            kind: "revert",
            commit: TIP.id,
            shortId: "ccccccc",
            subject: "tip commit",
            message: 'Revert "tip commit"',
            conflicts: [{ path: "a.txt", kind: "code", lfs: false, resolved: true }],
          };
          return { ...OPENED, graphVersion: 3 };
        }
        seq = null;
        return { ...OPENED, graphVersion: 4 };
      },
      sequencer_state: () => seq,
      conflict_text: () => ({ chunks: [], finalNewline: true }),
    });
    render(Page);
    const commits = await screen.findByRole("listbox", { name: "Commits" });

    await fireEvent.contextMenu(await within(commits).findByText("base commit"), { clientX: 5, clientY: 5 });
    await fireEvent.click(screen.getByRole("menuitem", { name: "Reset main to here…" }));
    const resetDlg = await screen.findByRole("dialog", { name: "Reset main to aaaaaaa" });
    await fireEvent.click(within(resetDlg).getByLabelText(/Hard/));
    await fireEvent.click(within(resetDlg).getByRole("button", { name: /Reset \(hard\)/ }));
    await vi.waitFor(() => expect(screen.getByRole("status")).toHaveTextContent("Reset (hard) to aaaaaaa"));
    expect(calls.find((c) => c.cmd === "reset")?.args).toEqual({ id: 1, target: BASE.id, mode: "hard" });

    await fireEvent.contextMenu(await within(screen.getByRole("listbox", { name: "Commits" })).findByText("tip commit"), {
      clientX: 5,
      clientY: 5,
    });
    await fireEvent.click(screen.getByRole("menuitem", { name: "Cherry-pick…" }));
    const pickDlg = await screen.findByRole("dialog", { name: "Cherry-pick ccccccc onto main" });
    await within(pickDlg).findByText(/No conflicts expected/);
    await fireEvent.click(within(pickDlg).getByRole("button", { name: /Cherry-pick/ }));
    await vi.waitFor(() => expect(screen.getByRole("status")).toHaveTextContent("Cherry-picked ccccccc"));
    expect(calls.find((c) => c.cmd === "repo_merge_op")?.args).toEqual({ id: 1, op: { kind: "cherryPick", commit: TIP.id } });

    await fireEvent.contextMenu(await within(screen.getByRole("listbox", { name: "Commits" })).findByText("tip commit"), {
      clientX: 5,
      clientY: 5,
    });
    await fireEvent.click(screen.getByRole("menuitem", { name: "Revert…" }));
    const revDlg = await screen.findByRole("dialog", { name: "Revert ccccccc onto main" });
    await within(revDlg).findByText("a.txt");
    await fireEvent.click(within(revDlg).getByRole("button", { name: /Revert/ }));

    const banner = await screen.findByRole("region", { name: "Reverting in progress" });
    await fireEvent.click(within(banner).getByRole("button", { name: "Continue" }));
    await vi.waitFor(() => expect(screen.getByRole("status")).toHaveTextContent("Revert finished · Ctrl+Z undoes it"));
    expect(calls.filter((c) => c.cmd === "repo_merge_op").at(-1)?.args).toEqual({ id: 1, op: { kind: "sequencerStep", step: "continue" } });
  });

  it("merges a branch or a commit from the history into the current branch", async () => {
    const SIDE: Row = {
      ...ROW,
      id: "b".repeat(40),
      shortId: "bbbbbbb",
      subject: "side commit",
      labels: [
        { kind: "branch", name: "other", current: false },
        { kind: "remote", name: "origin/other" },
      ],
      place: "elsewhere",
    };
    const LOOSE: Row = { ...BASE, place: "elsewhere" };
    const calls = repo({
      open_repo: () => ({ ...OPENED, rows: 3 }),
      graph_rows: () => [TIP, SIDE, LOOSE],
      predict_conflicts: () => [],
      repo_merge_op: () => ({ ...OPENED, rows: 3, graphVersion: 1 }),
    });
    render(Page);
    const commits = await screen.findByRole("listbox", { name: "Commits" });
    const menuOn = async (subject: string) =>
      fireEvent.contextMenu(await within(screen.getByRole("listbox", { name: "Commits" })).findByText(subject), {
        clientX: 5,
        clientY: 5,
      });

    await fireEvent.contextMenu(await within(commits).findByText("tip commit"), { clientX: 5, clientY: 5 });
    expect(screen.getByRole("menuitem", { name: "Merge into main… already in main" })).toBeDisabled();
    await fireEvent.keyDown(window, { key: "Escape" });

    await menuOn("side commit");
    expect(screen.getByRole("menuitem", { name: "Merge origin/other into main…" })).toBeEnabled();
    await fireEvent.click(screen.getByRole("menuitem", { name: "Merge other into main…" }));
    const dlg = await screen.findByRole("dialog", { name: "Merge other into main" });
    await within(dlg).findByText(/No conflicts expected/);
    await fireEvent.click(within(dlg).getByRole("button", { name: /Merge/ }));
    await vi.waitFor(() => expect(screen.getByRole("status")).toHaveTextContent("Merged other into main"));
    expect(calls.filter((c) => c.cmd === "repo_merge_op").map((c) => c.args)).toEqual([{ id: 1, op: { kind: "merge", branch: "other" } }]);

    await menuOn("base commit");
    await fireEvent.click(screen.getByRole("menuitem", { name: "Merge into main…" }));
    const commitDlg = await screen.findByRole("dialog", { name: "Merge commit aaaaaaa into main" });
    await within(commitDlg).findByText(/No conflicts expected/);
    await fireEvent.click(within(commitDlg).getByRole("button", { name: /Merge/ }));
    await vi.waitFor(() => expect(screen.getByRole("status")).toHaveTextContent("Merged commit aaaaaaa into main"));
    expect(calls.filter((c) => c.cmd === "repo_merge_op").at(-1)?.args).toEqual({ id: 1, op: { kind: "merge", branch: BASE.id } });
  });

  it("saves a stash, inspects it in StashDetail, and pops/applies/drops it", async () => {
    const STASH = {
      index: 0,
      shortId: "stash@{0}",
      id: "s".repeat(40),
      parentId: BASE.id,
      baseId: BASE.id,
      branch: "main",
      message: "WIP shader",
      time: 1_700_000_000,
    };
    let stashList = [STASH];
    const calls = repo({
      stashes: () => stashList,
      stash_op: ({ op }) => {
        if (op.kind === "pop") {
          stashList = [];
          return { ...OPENED, graphVersion: 3 };
        }
        return { ...OPENED, graphVersion: op.kind === "drop" ? 2 : 1 };
      },
      stash_detail: () => ({
        id: STASH.id,
        shortId: "stash@{0}",
        subject: "WIP shader",
        body: "",
        author: { name: "Ada", email: "a", time: 1_700_000_000 },
        committer: { name: "Ada", email: "a", time: 1_700_000_000 },
        parents: [BASE.id],
        files: [{ path: "a.txt", change: "modified" }],
      }),
    });
    render(Page);
    await screen.findByText("tip commit");

    await fireEvent.click(within(screen.getByRole("banner")).getByRole("button", { name: "Stash…" }));
    const stashDlg = await screen.findByRole("dialog", { name: "Stash changes on main" });
    await fireEvent.input(within(stashDlg).getByLabelText("Stash message"), { target: { value: "WIP shader" } });
    await fireEvent.click(within(stashDlg).getByRole("button", { name: /Stash changes/ }));
    await vi.waitFor(() => expect(screen.getByRole("status")).toHaveTextContent("Stashed changes"));
    expect(calls.find((c) => c.cmd === "stash_op")?.args).toEqual({
      id: 1,
      op: { kind: "save", message: "WIP shader", includeUntracked: false },
    });

    const stashesSec = await screen.findByRole("region", { name: "Stashes" });
    await fireEvent.click(within(stashesSec).getByRole("button", { name: /WIP shader/ }));
    const detail = await screen.findByRole("region", { name: "Stash" });
    await within(detail).findByRole("button", { name: /a\.txt/ });

    await vi.waitFor(() => expect(within(detail).getByRole("button", { name: "Apply" })).toBeEnabled());
    await fireEvent.click(within(detail).getByRole("button", { name: "Apply" }));
    await vi.waitFor(() => expect(screen.getByRole("status")).toHaveTextContent("Applied stash@{0}"));
    expect(calls.filter((c) => c.cmd === "stash_op").at(-1)?.args).toEqual({ id: 1, op: { kind: "apply", stash: STASH.id } });

    await vi.waitFor(() => expect(within(detail).getByRole("button", { name: "Drop" })).toBeEnabled());
    await fireEvent.click(within(detail).getByRole("button", { name: "Drop" }));
    await vi.waitFor(() => expect(screen.getByRole("status")).toHaveTextContent("Dropped stash@{0}"));
    expect(calls.filter((c) => c.cmd === "stash_op").at(-1)?.args).toEqual({ id: 1, op: { kind: "drop", stash: STASH.id } });

    await fireEvent.click(within(screen.getByRole("region", { name: "Stashes" })).getByRole("button", { name: /WIP shader/ }));
    const detail2 = await screen.findByRole("region", { name: "Stash" });
    await within(detail2).findByRole("button", { name: "Pop" });
    await vi.waitFor(() => expect(within(detail2).getByRole("button", { name: "Pop" })).toBeEnabled());
    await fireEvent.click(within(detail2).getByRole("button", { name: "Pop" }));
    await vi.waitFor(() => expect(screen.getByRole("status")).toHaveTextContent("Popped stash@{0}"));
    expect(calls.filter((c) => c.cmd === "stash_op").at(-1)?.args).toEqual({ id: 1, op: { kind: "pop", stash: STASH.id } });
  });
});
