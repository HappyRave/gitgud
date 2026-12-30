import { emit } from "@tauri-apps/api/event";
import { fireEvent, render, screen, within } from "@testing-library/svelte";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Commands, OverlapFile, Row, Status } from "$lib/api";
import { prefs } from "$lib/prefs.svelte";
import { mkOpened } from "$lib/test/fixtures";
import { app, type Handlers, type News, resetPageTestState, ROW, STATUS, tell } from "$lib/test/page";
import Page from "./+page.svelte";

afterEach(resetPageTestState);

describe("start page: working-copy diffs and hunks", () => {
  const HUNK_DIFF = {
    path: "a.txt",
    binary: false,
    hunks: [
      {
        oldStart: 3,
        oldLines: 1,
        newStart: 3,
        newLines: 1,
        lines: [
          { kind: "removed" as const, old: 3, new: null, text: "old" },
          { kind: "added" as const, old: null, new: 3, text: "new" },
        ],
      },
    ],
  };

  it("clicking a changed file shows its diff with Stage hunk", async () => {
    const calls = app({ launch_path: () => "C:/work/repo", file_diff: () => HUNK_DIFF });
    render(Page);

    await fireEvent.click(await screen.findByRole("button", { name: "a.txt" }));

    expect(await screen.findByRole("region", { name: "Unstaged changes in a.txt" })).toBeInTheDocument();
    expect(calls.find((c) => c.cmd === "file_diff")?.args).toEqual({ id: 1, target: { kind: "worktree", side: "unstaged" }, path: "a.txt" });
    expect(screen.getByRole("button", { name: "Stage hunk @@ -3 +3 @@" })).toBeInTheDocument();
  });

  it("staging a hunk sends its header and refreshes the diff", async () => {
    let staged = false;
    const calls = app({
      launch_path: () => "C:/work/repo",
      repo_status: () =>
        staged
          ? { ...STATUS, entries: [{ path: "a.txt", kind: "tracked", index: "modified", worktree: "modified" }] }
          : STATUS,
      file_diff: () => HUNK_DIFF,
      file_stamp: () => (staged ? "a.txt:staged" : "a.txt"),
      worktree_mutate: () => {
        staged = true;
        return mkOpened();
      },
    });
    render(Page);
    await fireEvent.click(await screen.findByRole("button", { name: "a.txt" }));

    await fireEvent.click(await screen.findByRole("button", { name: "Stage hunk @@ -3 +3 @@" }));

    await vi.waitFor(() => expect(calls.filter((c) => c.cmd === "file_diff")).toHaveLength(2));
    expect(calls.find((c) => c.cmd === "worktree_mutate")?.args).toEqual({
      id: 1,
      action: {
        kind: "stageHunk",
        path: "a.txt",
        hunk: { oldStart: 3, oldLines: 1, newStart: 3, newLines: 1 },
      },
    });
    expect(await screen.findByRole("list", { name: "Staged" })).toHaveTextContent("a.txt");
  });

  it("discarding a hunk or a file sends it to Rust, and Ctrl+Z can bring it back", async () => {
    const calls = app({
      launch_path: () => "C:/work/repo",
      file_diff: () => HUNK_DIFF,
      worktree_mutate: () => mkOpened(),
      revert_op: () => ({ opened: mkOpened(), action: "Discard a.txt" }),
    });
    render(Page);
    await fireEvent.click(await screen.findByRole("button", { name: "a.txt" }));

    await fireEvent.click(await screen.findByRole("button", { name: "Discard hunk @@ -3 +3 @@" }));
    await vi.waitFor(() => expect(screen.getByRole("button", { name: "Discard a.txt" })).toBeEnabled());
    await fireEvent.click(screen.getByRole("button", { name: "Discard a.txt" }));
    await vi.waitFor(() =>
      expect(calls.some((c) => c.cmd === "worktree_mutate" && (c.args as { action: { kind: string } }).action.kind === "discard")).toBe(true),
    );
    await fireEvent.keyDown(window, { key: "z", ctrlKey: true });

    expect(calls.filter((c) => c.cmd === "worktree_mutate").map((c) => c.args)).toEqual([
      {
        id: 1,
        action: {
          kind: "discardHunk",
          path: "a.txt",
          hunk: { oldStart: 3, oldLines: 1, newStart: 3, newLines: 1 },
        },
      },
      {
        id: 1,
        action: {
          kind: "discard",
          paths: ["a.txt"],
        },
      },
    ]);
    expect(await screen.findByRole("status")).toHaveTextContent("Undid: Discard a.txt");
  });

  it("a stale hunk shows Rust's message", async () => {
    app({
      launch_path: () => "C:/work/repo",
      file_diff: () => HUNK_DIFF,
      worktree_mutate: () => {
        throw "a.txt changed since its diff was shown; look again and retry";
      },
    });
    render(Page);
    await fireEvent.click(await screen.findByRole("button", { name: "a.txt" }));

    await fireEvent.click(await screen.findByRole("button", { name: "Stage hunk @@ -3 +3 @@" }));

    expect(await screen.findByRole("alert")).toHaveTextContent("changed since its diff was shown");
  });

  it("untracked files show their diff without hunk buttons", async () => {
    app({
      launch_path: () => "C:/work/repo",
      repo_status: () => ({ ...STATUS, entries: [{ path: "n.txt", kind: "untracked", index: null, worktree: null }] }),
      file_diff: () => ({ ...HUNK_DIFF, path: "n.txt" }),
    });
    render(Page);

    await fireEvent.click(await screen.findByRole("button", { name: "n.txt" }));

    await screen.findByRole("region", { name: "Unstaged changes in n.txt" });
    expect(screen.queryByRole("button", { name: /Stage hunk/ })).not.toBeInTheDocument();
  });

  it("the diff closes when its file leaves that side", async () => {
    let clean = false;
    app({
      launch_path: () => "C:/work/repo",
      repo_status: () => (clean ? { ...STATUS, entries: [] } : STATUS),
      file_diff: () => HUNK_DIFF,
      refresh_repo: () => {
        clean = true;
        return mkOpened();
      },
    });
    render(Page);
    await fireEvent.click(await screen.findByRole("button", { name: "a.txt" }));
    await screen.findByRole("region", { name: "Unstaged changes in a.txt" });

    await emit("repo-changed", { id: 1, changes: null });

    await vi.waitFor(() => expect(screen.queryByRole("region", { name: /changes in a\.txt/ })).not.toBeInTheDocument());
  });

  it("a download above the limit asks in a heads-up, only in its own repo", async () => {
    const ask: News = { kind: "follow", toDownload: { bytes: 2 ** 30, files: 12 }, ask: true, offers: [], fresh: [] };
    app({ launch_path: () => "C:/work/repo" });
    render(Page);
    await screen.findByRole("button", { name: "a.txt" });

    await tell(ask, 2);
    expect(screen.queryByRole("alert", { name: "LFS heads-up" })).not.toBeInTheDocument();
    await tell(ask);
    expect(await screen.findByRole("alert", { name: "LFS heads-up" })).toHaveTextContent("12 files. Exceeds the automatic download limit (500 MB).");
  });
});

describe("start page: commit detail", () => {
  const WIP: Row = { ...ROW, id: "", shortId: "", subject: "Uncommitted changes", wip: true, labels: [] };
  const DETAIL = {
    id: ROW.id,
    shortId: ROW.shortId,
    subject: "first commit",
    body: "",
    author: { name: "Ada", email: "ada@example.invalid", time: 0 },
    committer: { name: "Ada", email: "ada@example.invalid", time: 0 },
    parents: [],
    files: [{ path: "a.txt", change: "added" as const }],
  };

  function withHistory(extra: Handlers = {}) {
    return app({
      launch_path: () => "C:/work/repo",
      open_repo: () => mkOpened({ rows: 2 }),
      graph_rows: () => [WIP, ROW],
      commit_detail: () => DETAIL,
      file_diff: () => ({ path: "a.txt", binary: false, hunks: [] }),
      ...extra,
    });
  }

  it("selecting a commit shows it in place of the working copy", async () => {
    const calls = withHistory();
    render(Page);

    await fireEvent.click(await screen.findByText("first commit"));

    expect(await screen.findByRole("region", { name: "Commit" })).toBeInTheDocument();
    expect(screen.queryByRole("form", { name: "Commit" })).not.toBeInTheDocument();
    expect(calls.find((c) => c.cmd === "commit_detail")?.args).toEqual({ id: 1, commit: ROW.id });
  });

  it("selecting the WIP row goes back to the working copy", async () => {
    withHistory();
    render(Page);
    await fireEvent.click(await screen.findByText("first commit"));
    await screen.findByRole("region", { name: "Commit" });

    await fireEvent.click(screen.getByText("Uncommitted changes"));

    expect(screen.queryByRole("region", { name: "Commit" })).not.toBeInTheDocument();
    expect(screen.getByRole("form", { name: "Commit" })).toBeInTheDocument();
  });

  it("closing the detail also clears the highlighted row", async () => {
    withHistory();
    render(Page);
    const row = (await screen.findByText("first commit")).closest("li")!;
    await fireEvent.click(row);
    await screen.findByRole("region", { name: "Commit" });

    await fireEvent.click(screen.getByRole("button", { name: "Back to working copy" }));

    expect(screen.queryByRole("region", { name: "Commit" })).not.toBeInTheDocument();
    expect(row).toHaveAttribute("aria-selected", "false");
  });

  it("a rebuilt graph drops the selection", async () => {
    withHistory({ refresh_repo: () => mkOpened({ rows: 2, graphVersion: 1 }) });
    render(Page);
    await fireEvent.click(await screen.findByText("first commit"));
    await screen.findByRole("region", { name: "Commit" });

    await emit("repo-changed", { id: 1, changes: null });

    await vi.waitFor(() => expect(screen.queryByRole("region", { name: "Commit" })).not.toBeInTheDocument());
  });
});

describe("start page: staging and committing", () => {
  const STAGED: Status = {
    ...STATUS,
    entries: [{ path: "a.txt", kind: "tracked", index: "modified", worktree: null }],
  };

  it("stages a file and shows the refreshed status", async () => {
    let current = STATUS;
    const calls = app({
      launch_path: () => "C:/work/repo",
      repo_status: () => current,
      worktree_mutate: () => {
        current = STAGED;
        return mkOpened();
      },
    });
    render(Page);

    await fireEvent.click(await screen.findByRole("button", { name: "Stage a.txt" }));

    expect(await screen.findByRole("list", { name: "Staged" })).toHaveTextContent("a.txt");
    expect(calls.find((c) => c.cmd === "worktree_mutate")?.args).toEqual({ id: 1, action: { kind: "stage", paths: ["a.txt"] } });
    expect(screen.getByRole("button", { name: "Commit 1 file" })).toBeInTheDocument();
  });

  it("commits, then refetches the graph when its version moved", async () => {
    let version = 0;
    const subjects = ["first commit"];
    const calls = app({
      launch_path: () => "C:/work/repo",
      repo_status: () => (version === 0 ? STAGED : { ...STATUS, entries: [] }),
      graph_rows: () => subjects.map((subject, i) => ({ ...ROW, id: `${i}`, subject })),
      commit: ({ message }: Commands["commit"]["args"]) => {
        subjects.unshift(message);
        version++;
        return mkOpened({ rows: subjects.length, graphVersion: version });
      },
    });
    render(Page);
    await screen.findByText("first commit");

    await fireEvent.input(screen.getByRole("textbox", { name: "Commit message" }), { target: { value: "second" } });
    await fireEvent.click(screen.getByRole("button", { name: "Commit 1 file" }));

    expect(await screen.findByText("second")).toBeInTheDocument();
    expect(calls.find((c) => c.cmd === "commit")?.args).toEqual({ id: 1, message: "second" });
    expect(calls.filter((c) => c.cmd === "graph_rows")).toHaveLength(2);
    expect(screen.getByText("All committed")).toBeInTheDocument();
    await vi.waitFor(() => expect(screen.getByRole("textbox", { name: "Commit message" })).toHaveValue(""));
  });

  it("shows git's message when a commit is rejected, and keeps the message", async () => {
    app({
      launch_path: () => "C:/work/repo",
      repo_status: () => STAGED,
      commit: () => {
        throw "lint: trailing whitespace in a.txt";
      },
    });
    render(Page);
    await screen.findByText("first commit");

    await fireEvent.input(screen.getByRole("textbox", { name: "Commit message" }), { target: { value: "wip" } });
    await fireEvent.click(screen.getByRole("button", { name: "Commit 1 file" }));

    expect(await screen.findByRole("alert")).toHaveTextContent("lint: trailing whitespace in a.txt");
    expect(screen.getByRole("textbox", { name: "Commit message" })).toHaveValue("wip");
  });
});

describe("compare view (R12-B)", () => {
  it("opens from a commit's menu, takes B's version of a file, and closes back to the history", async () => {
    const calls = app({
      launch_path: () => "C:/work/repo",
      tags: () => [],
      compare: () => ({
        a: "a".repeat(40),
        b: "b".repeat(40),
        base: "a".repeat(40),
        mode: "brings",
        from: "a".repeat(40),
        onlyA: { count: 0, commits: [] },
        onlyB: { count: 1, commits: [{ id: "b".repeat(40), shortId: "bbbbbbb", subject: "later work", author: "JG", time: 1_700_000_100 }] },
        files: [{ path: "a.txt", change: "modified" }],
      }),
      file_diff: () => ({ path: "a.txt", binary: false, hunks: [] }),
      predict_conflicts: () => [],
      take_version: () => mkOpened(),
    });
    render(Page);
    await fireEvent.contextMenu(await screen.findByText("first commit"), { clientX: 5, clientY: 5 });
    await fireEvent.click(screen.getByRole("menuitem", { name: /Compare with main/ }));

    const view = await screen.findByRole("region", { name: "Compare" });
    expect(await within(view).findByText("later work")).toBeInTheDocument();
    expect(calls.find((c) => c.cmd === "compare")?.args).toEqual({
      id: 1,
      a: { kind: "rev", rev: "a".repeat(40) },
      b: { kind: "rev", rev: "main" },
      mode: "brings",
    });
    expect(screen.queryByRole("listbox", { name: "Commits" })).not.toBeInTheDocument();

    await fireEvent.click(await within(view).findByRole("button", { name: "Take B's" }));
    await vi.waitFor(() => expect(screen.getByRole("status")).toHaveTextContent("Took a.txt from main · Ctrl+Z to undo"));
    expect(calls.find((c) => c.cmd === "take_version")?.args).toEqual({ id: 1, rev: "b".repeat(40), path: "a.txt" });

    await fireEvent.keyDown(window, { key: "Escape" });
    expect(await screen.findByRole("listbox", { name: "Commits" })).toBeInTheDocument();
  });
});

describe("overlap radar (R11-B)", () => {
  const SCENE: OverlapFile = {
    path: "a.txt",
    risk: "wontMerge",
    on: "origin/main",
    trunk: false,
    authors: ["JG"],
    commits: 1,
    newest: Math.floor(Date.now() / 1000) - 40 * 60,
    newestCommit: "c".repeat(40),
    dirty: true,
  };
  const radar = (files = [SCENE], fresh = files): News => ({ kind: "overlap", overlap: { against: ["origin/main"], files }, fresh });

  it("names the main branch for its files and offers a merge, not a pull, for them", async () => {
    const files = [{ ...SCENE, trunk: true }];
    const calls = app({
      launch_path: () => "C:/work/repo",
      repo_status: () => ({ ...STATUS, entries: [{ path: "a.txt", kind: "tracked", index: "modified", worktree: null }] }),
      news: [{ kind: "overlap", overlap: { against: ["origin/Adventure", "origin/main"], files }, fresh: files }],
      predict_conflicts: () => [],
    });
    render(Page);
    const line = await screen.findByRole("status", { name: "Also changed on the remote" });
    expect(line).toHaveTextContent("1 modified file also changed on origin/main");
    expect(screen.queryByText(/changed on origin\/Adventure/)).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Pull now" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Commit, then pull" })).not.toBeInTheDocument();

    const toast = await screen.findByRole("alert", { name: "Overlap heads-up" });
    expect(toast).toHaveTextContent("Can't be merged as text: merge origin/main.");
    await fireEvent.click(within(toast).getByRole("button", { name: "Merge origin/main…" }));
    expect(await screen.findByRole("dialog")).toBeInTheDocument();
    await vi.waitFor(() =>
      expect(calls.find((c) => c.cmd === "predict_conflicts")?.args).toMatchObject({ op: { kind: "merge", branch: "origin/main" } }),
    );
  });

  it("gives a heads-up, marks the row, and commits then pulls", async () => {
    let version = 0;
    const calls = app({
      launch_path: () => "C:/work/repo",
      repo_status: () =>
        version === 0 ? { ...STATUS, entries: [{ path: "a.txt", kind: "tracked", index: "modified", worktree: null }] } : STATUS,
      news: [radar()],
      commit: () => {
        version++;
        return mkOpened();
      },
      pull: () => ({ opened: mkOpened(), outcome: { kind: "upToDate" }, lfs: null }),
    });
    render(Page);
    await screen.findByText("first commit");

    const toast = await screen.findByRole("alert", { name: "Overlap heads-up" });
    expect(toast).toHaveTextContent("a.txt changed on origin/main 40 min ago");
    expect(toast).toHaveTextContent("Changed by JG; also modified in the working copy");
    expect(screen.getByText(/won't merge/, { selector: ".mark" })).toBeInTheDocument();
    expect(screen.getByRole("status", { name: "Also changed on the remote" })).toBeInTheDocument();

    await fireEvent.click(within(toast).getByRole("button", { name: "Commit, then pull" }));
    expect(screen.queryByRole("alert", { name: "Overlap heads-up" })).not.toBeInTheDocument();
    await tell(radar([SCENE], []));
    expect(screen.queryByRole("alert", { name: "Overlap heads-up" })).not.toBeInTheDocument();

    expect(screen.getByRole("textbox", { name: "Commit message" })).toHaveFocus();
    expect(screen.getByText(/^after this commit \(/)).toBeInTheDocument();
    await fireEvent.input(screen.getByRole("textbox", { name: "Commit message" }), { target: { value: "MD - lobby" } });
    await fireEvent.click(screen.getByRole("button", { name: "Commit 1 file" }));
    await vi.waitFor(() => expect(calls.some((c) => c.cmd === "pull")).toBe(true));
    expect(calls.findIndex((c) => c.cmd === "commit")).toBeLessThan(calls.findIndex((c) => c.cmd === "pull"));
  });

  it("holds the pull until a commit that undoes another is confirmed", async () => {
    const reversions = [{ commit: "d".repeat(40), shortId: "ddddddd", subject: "Horde spawn", author: "JG", paths: ["a.txt"] }];
    const calls = app({
      launch_path: () => "C:/work/repo",
      repo_status: () => ({ ...STATUS, entries: [{ path: "a.txt", kind: "tracked", index: "modified", worktree: null }] }),
      news: [radar()],
      commit: ({ undoCommits }: Commands["commit"]["args"]) => {
        if (!undoCommits) {
          throw { kind: "undoesCommits", reversions, message: "this commit would undo ddddddd" };
        }
        return mkOpened();
      },
      pull: () => ({ opened: mkOpened(), outcome: { kind: "upToDate" }, lfs: null }),
    });
    const ran = (cmd: string) => calls.filter((c) => c.cmd === cmd).length;
    render(Page);
    await screen.findByText("first commit");

    const toast = await screen.findByRole("alert", { name: "Overlap heads-up" });
    await fireEvent.click(within(toast).getByRole("button", { name: "Commit, then pull" }));
    await fireEvent.input(screen.getByRole("textbox", { name: "Commit message" }), { target: { value: "MD - lobby" } });
    await fireEvent.click(screen.getByRole("button", { name: "Commit 1 file" }));

    const dialog = await screen.findByRole("dialog", { name: "Commit reverts 1 earlier commit" });
    expect(screen.queryByText(/would undo ddddddd/)).toBeNull();
    expect(ran("pull")).toBe(0);

    await fireEvent.click(within(dialog).getByRole("button", { name: "Commit anyway" }));
    await vi.waitFor(() => expect(ran("pull")).toBe(1));
    expect(ran("commit")).toBe(2);
  });

  it("says it again when origin changes the file again", async () => {
    const calls = app({ launch_path: () => "C:/work/repo", news: [radar()] });
    render(Page);
    const toast = await screen.findByRole("alert", { name: "Overlap heads-up" });
    await fireEvent.click(within(toast).getByRole("button", { name: "Dismiss" }));

    await tell(radar([{ ...SCENE, newestCommit: "d".repeat(40) }]));
    expect(await screen.findByRole("alert", { name: "Overlap heads-up" })).toBeInTheDocument();
    expect(calls.some((c) => c.cmd === "notify")).toBe(false);
  });

  it("stays quiet for files git can merge", async () => {
    app({ launch_path: () => "C:/work/repo", news: [radar([{ ...SCENE, risk: "mayConflict" }], [])] });
    render(Page);
    expect(await screen.findByText(/may conflict/, { selector: ".mark" })).toBeInTheDocument();
    expect(screen.queryByRole("alert", { name: "Overlap heads-up" })).not.toBeInTheDocument();
  });

  it("sends a Windows notification while gitgud is in the background, unless turned off", async () => {
    const focus = vi.spyOn(document, "hasFocus").mockReturnValue(false);
    try {
      const calls = app({ launch_path: () => "C:/work/repo", news: [radar()] });
      render(Page);
      await vi.waitFor(() => expect(calls.some((c) => c.cmd === "notify")).toBe(true));
      const args = calls.find((c) => c.cmd === "notify")!.args as { title: string; body: string };
      expect(args.title).toBe("gitgud · repo: a.txt changed on origin/main 40 min ago");
      expect(args.body).toMatch(/^Changed by JG/);
    } finally {
      focus.mockRestore();
    }
  });

  it("doesn't notify with the setting off", async () => {
    const focus = vi.spyOn(document, "hasFocus").mockReturnValue(false);
    prefs.overlapNotify = false;
    try {
      const calls = app({ launch_path: () => "C:/work/repo", news: [radar()] });
      render(Page);
      expect(await screen.findByRole("alert", { name: "Overlap heads-up" })).toBeInTheDocument();
      expect(calls.some((c) => c.cmd === "notify")).toBe(false);
    } finally {
      prefs.overlapNotify = true;
      focus.mockRestore();
    }
  });
});
