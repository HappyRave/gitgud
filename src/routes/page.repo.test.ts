import { emit } from "@tauri-apps/api/event";
import { fireEvent, render, screen, within } from "@testing-library/svelte";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Commands, Row, Status } from "$lib/api";
import { Failure, type WireFailure } from "$lib/failure";
import { prefs } from "$lib/prefs.svelte";
import { commitDetail, job, mkOpened, repoState } from "$lib/test/fixtures";
import { app, EMPTY_LIB, resetPageTestState, ROW, STATUS } from "$lib/test/page";
import Page from "./+page.svelte";

afterEach(resetPageTestState);

describe("start page: opening a repo", () => {
  it("asks for a repo when none was given at launch", async () => {
    app();
    render(Page);

    expect(await screen.findByText("No repositories")).toBeInTheDocument();
  });

  it("opens the launch path: history in the centre, changes beside it", async () => {
    const calls = app({ launch_path: () => "C:/work/repo" });
    render(Page);

    expect(await screen.findByText("first commit")).toBeInTheDocument();
    expect(screen.getByRole("list", { name: "Changes" })).toHaveTextContent("a.txt");
    expect(calls.find((c) => c.cmd === "open_repo")?.args).toEqual({ path: "C:/work/repo" });
    expect(calls.find((c) => c.cmd === "repo_state")?.args).toEqual({ id: 1 });
  });

  it("shows the history while the changes are read, never calling the repo clean meanwhile", async () => {
    let read!: () => void;
    const status = { ...STATUS, entries: [] };
    app({
      launch_path: () => "C:/work/repo",
      open_repo: () => mkOpened({ state: repoState({ read: 1, status, statusPending: true }) }),
      refresh_repo: () =>
        new Promise((resolve) => (read = () => resolve(mkOpened({ state: repoState({ read: 2, status: STATUS }) })))),
    });
    render(Page);

    expect(await screen.findByText("first commit")).toBeInTheDocument();
    const pane = screen.getByRole("group", { name: "Working copy pane" });
    expect(pane).toHaveTextContent("Reading changes…");
    expect(pane).not.toHaveTextContent("All committed");

    read();
    expect(await screen.findByText("a.txt")).toBeInTheDocument();
    expect(pane).not.toHaveTextContent("Reading changes…");
  });

  it("opens the folder picked in the dialog", async () => {
    const calls = app({ "plugin:dialog|open": () => "C:/work/repo", library_mutate: () => EMPTY_LIB });
    render(Page);

    await fireEvent.click(screen.getByRole("button", { name: "Open repository…" }));

    expect(await screen.findByText("first commit")).toBeInTheDocument();
    expect(calls.find((c) => c.cmd === "plugin:dialog|open")?.args).toMatchObject({ options: { directory: true } });
    expect(calls.find((c) => c.cmd === "library_mutate")?.args).toEqual({
      op: { kind: "addRepos", entries: [{ path: "C:/work/repo", folderPath: null }] },
    });
  });

  it("opens a second repo in a new tab and closing a tab calls close_repo", async () => {
    const calls = app({ launch_path: () => "C:/one", "plugin:dialog|open": () => "C:/two", library_mutate: () => EMPTY_LIB });
    render(Page);
    await screen.findByText("first commit");

    await fireEvent.click(screen.getByRole("button", { name: "Open repository…" }));

    const graphIds = () => calls.filter((c) => c.cmd === "graph_rows").map((c) => (c.args as { id: number }).id);
    await vi.waitFor(() => expect(graphIds()).toEqual([1, 2]));
    expect(calls.some((c) => c.cmd === "close_repo")).toBe(false);

    await fireEvent.click(screen.getByRole("button", { name: "Close one" }));
    await vi.waitFor(() => expect(calls.filter((c) => c.cmd === "close_repo").map((c) => c.args)).toEqual([{ id: 1 }]));
  });

  it("does nothing when the picker is cancelled", async () => {
    const calls = app({ "plugin:dialog|open": () => null });
    render(Page);

    await fireEvent.click(screen.getByRole("button", { name: "Open repository…" }));

    expect(await screen.findByText("No repositories")).toBeInTheDocument();
    expect(calls.some((c) => c.cmd === "open_repo")).toBe(false);
  });

  it("shows why a folder can't be opened", async () => {
    app({
      launch_path: () => "C:/not-a-repo",
      open_repo: () => {
        throw "C:/not-a-repo is not inside a git repository";
      },
    });
    render(Page);

    expect(await screen.findByRole("alert")).toHaveTextContent("C:/not-a-repo is not inside a git repository");
  });

  it("keeps the open repo when the next one fails", async () => {
    let opens = 0;
    const calls = app({
      launch_path: () => "C:/work/repo",
      "plugin:dialog|open": () => "C:/not-a-repo",
      library_mutate: () => EMPTY_LIB,
      open_repo: ({ path }: Commands["open_repo"]["args"]) => {
        if (opens++ > 0) {
          throw `${path} is not inside a git repository`;
        }
        return mkOpened({ root: path });
      },
    });
    render(Page);
    await screen.findByText("first commit");

    await fireEvent.click(screen.getByRole("button", { name: "Open repository…" }));

    expect(await screen.findByRole("alert")).toHaveTextContent("C:/not-a-repo is not inside a git repository");
    expect(screen.getByText("first commit")).toBeInTheDocument();
    expect(calls.some((c) => c.cmd === "close_repo")).toBe(false);
  });
});

describe("start page: undo and redo", () => {
  const REVERTED = { opened: mkOpened(), action: "Stage a.txt" };

  it("Ctrl+Z undoes, Ctrl+Y redoes, and the status line names the action", async () => {
    const calls = app({ launch_path: () => "C:/work/repo", revert_op: () => REVERTED });
    render(Page);
    await screen.findByText("first commit");

    await fireEvent.keyDown(window, { key: "z", ctrlKey: true });
    expect(await screen.findByRole("status")).toHaveTextContent("Undid: Stage a.txt");

    await fireEvent.keyDown(window, { key: "y", ctrlKey: true });
    await vi.waitFor(() => expect(screen.getByRole("status")).toHaveTextContent("Redid: Stage a.txt"));
    expect(calls.filter((c) => c.cmd === "revert_op").map((c) => c.args)).toEqual([
      { id: 1, target: { kind: "undo" } },
      { id: 1, target: { kind: "redo" } },
    ]);
    expect(calls.filter((c) => c.cmd === "repo_state")).toHaveLength(3);
  });

  it("quick repeated presses each count, in order", async () => {
    let release!: () => void;
    let undos = 0;
    const calls = app({
      launch_path: () => "C:/work/repo",
      revert_op: ({ target }) => {
        if (target.kind === "undo") {
          undos++;
          return undos === 1 ? new Promise((r) => (release = () => r(REVERTED))) : REVERTED;
        }
        return REVERTED;
      },
    });
    render(Page);
    await screen.findByText("first commit");

    await fireEvent.keyDown(window, { key: "z", ctrlKey: true });
    await fireEvent.keyDown(window, { key: "z", ctrlKey: true });
    await fireEvent.keyDown(window, { key: "y", ctrlKey: true });
    release();

    await vi.waitFor(() =>
      expect(calls.filter((c) => c.cmd === "revert_op").map((c) => (c.args as { target: { kind: string } }).target.kind)).toEqual([
        "undo",
        "undo",
        "redo",
      ]),
    );
  });

  it("Ctrl+Z in the commit message stays text undo", async () => {
    const calls = app({ launch_path: () => "C:/work/repo", revert_op: () => REVERTED });
    render(Page);
    await screen.findByText("first commit");

    await fireEvent.keyDown(screen.getByRole("textbox", { name: "Commit message" }), { key: "z", ctrlKey: true });

    expect(calls.some((c) => c.cmd === "revert_op")).toBe(false);
  });

  it("the header buttons do the same", async () => {
    const calls = app({ launch_path: () => "C:/work/repo", revert_op: () => REVERTED });
    render(Page);
    await screen.findByText("first commit");

    await fireEvent.click(screen.getByRole("button", { name: "Undo" }));

    expect(await screen.findByRole("status")).toHaveTextContent("Undid: Stage a.txt");
    expect(calls.some((c) => c.cmd === "revert_op")).toBe(true);
  });

  it("shows why there is nothing to undo", async () => {
    app({
      launch_path: () => "C:/work/repo",
      revert_op: () => {
        throw "nothing to undo";
      },
    });
    render(Page);
    await screen.findByText("first commit");

    await fireEvent.keyDown(window, { key: "z", ctrlKey: true });

    expect(await screen.findByRole("alert")).toHaveTextContent("nothing to undo");
  });
});

describe("start page: sidebar", () => {
  it("lists branches and double-click checks one out", async () => {
    const calls = app({
      launch_path: () => "C:/work/repo",
      branches: () => ({
        local: [
          { name: "main", current: true, upstream: "origin/main", ahead: 1, behind: 0 },
          { name: "feature/login", current: false, upstream: null, ahead: 0, behind: 0 },
        ],
        remotes: [{ name: "origin", branches: ["origin/main"] }],
        fetched: null,
      }),
      branch_op: () => mkOpened({ graphVersion: 1 }),
    });
    render(Page);
    const branches = await screen.findByRole("region", { name: "Branches" });
    await within(branches).findByText("login");

    expect(within(branches).getByRole("button", { current: true })).toHaveTextContent("main1");
    await fireEvent.dblClick(within(branches).getByRole("button", { name: /login/ }));

    await vi.waitFor(() => expect(calls.filter((c) => c.cmd === "branch_op")?.at(0)?.args).toEqual({ id: 1, op: { kind: "checkout", branch: "feature/login" } }));
    await vi.waitFor(() => expect(calls.filter((c) => c.cmd === "repo_refs_extras")).toHaveLength(2));
  });

  it("the toolbar's branch pill finds a branch to switch to, or names a new one", async () => {
    const opened = () => mkOpened({ graphVersion: 1 });
    const calls = app({
      launch_path: () => "C:/work/repo",
      branches: () => ({
        local: [
          { name: "main", current: true, upstream: "origin/main", ahead: 0, behind: 0 },
          { name: "feature/login", current: false, upstream: null, ahead: 0, behind: 0 },
        ],
        remotes: [{ name: "origin", branches: ["origin/main", "origin/feature/logout"] }],
        fetched: null,
      }),
      branch_times: () => ({ "refs/heads/feature/login": Date.now() / 1000 - 600 }),
      branch_op: opened,
    });
    render(Page);
    const pill = await screen.findByRole("button", { name: "Current branch: main" });

    await fireEvent.click(pill);
    const options = () => within(screen.getByRole("dialog", { name: "Switch branch" })).getAllByRole("option").map((o) => o.textContent?.replace(/\s+/g, " ").trim());
    await vi.waitFor(() => expect(options()).toEqual(["feature/login 10 min check out", "feature/logout", "New branch… Ctrl+B"]));
    const input = screen.getByRole("textbox", { name: "Find a branch" });
    await fireEvent.keyDown(input, { key: "Enter" });
    await vi.waitFor(() => expect(calls.find((c) => c.cmd === "branch_op")?.args).toEqual({ id: 1, op: { kind: "checkout", branch: "feature/login" } }));
    expect(screen.queryByRole("dialog", { name: "Switch branch" })).toBeNull();

    await fireEvent.keyDown(window, { key: "K", ctrlKey: true, shiftKey: true });
    await fireEvent.input(await screen.findByRole("textbox", { name: "Find a branch" }), { target: { value: "out" } });
    await fireEvent.click(screen.getByRole("option", { name: /feature\/logout/ }));
    await vi.waitFor(() =>
      expect(calls.filter((c) => c.cmd === "branch_op").at(-1)?.args).toEqual({
        id: 1,
        op: { kind: "checkoutOption", option: { kind: "track", remote: "origin/feature/logout", local: "feature/logout", taken: false } },
      }),
    );

    await fireEvent.keyDown(window, { key: "K", ctrlKey: true, shiftKey: true });
    const again = await screen.findByRole("textbox", { name: "Find a branch" });
    await fireEvent.input(again, { target: { value: "fix/boat" } });
    await fireEvent.keyDown(again, { key: "Enter" });
    expect(await screen.findByRole("textbox", { name: /name/i })).toHaveValue("fix/boat");
  });

  it("Ctrl+Shift+K does nothing while the branches can't be read, and holds no other key back", async () => {
    app({ launch_path: () => "C:/work/repo", branches: () => Promise.reject("packed-refs is broken") });
    render(Page);
    expect(await screen.findByText(/packed-refs is broken/)).toBeInTheDocument();

    await fireEvent.keyDown(window, { key: "K", ctrlKey: true, shiftKey: true });
    await fireEvent.keyDown(window, { key: "b", ctrlKey: true });
    expect(await screen.findByRole("textbox", { name: /name/i })).toBeInTheDocument();
  });

  it("a rebase started elsewhere closes the branch list for good", async () => {
    let rebasing = false;
    app({
      launch_path: () => "C:/work/repo",
      rebase_state: () => (rebasing ? { branch: "main", onto: "origin/main", step: 1, total: 2, subject: "Add b", conflicts: [], editing: true } : null),
      branch_times: () => ({}),
      refresh_repo: () => mkOpened(),
    });
    render(Page);
    await fireEvent.click(await screen.findByRole("button", { name: "Current branch: main" }));
    expect(screen.getByRole("dialog", { name: "Switch branch" })).toBeInTheDocument();

    rebasing = true;
    await emit("repo-changed", { id: 1, changes: null });
    await vi.waitFor(() => expect(screen.queryByRole("dialog", { name: "Switch branch" })).toBeNull());
    rebasing = false;
    await emit("repo-changed", { id: 1, changes: null });
    await screen.findByRole("button", { name: "Current branch: main" });
    expect(screen.queryByRole("dialog", { name: "Switch branch" })).toBeNull();
  });

  it("a slow checkout shows what is running in the strip, over the last notice", async () => {
    let finish!: () => void;
    app({
      launch_path: () => "C:/work/repo",
      branches: () => ({
        local: [
          { name: "main", current: true, upstream: null, ahead: 0, behind: 0 },
          { name: "feature/login", current: false, upstream: null, ahead: 0, behind: 0 },
        ],
        remotes: [],
        fetched: null,
      }),
      revert_op: () => ({ action: "Stage a.txt", opened: mkOpened() }),
      branch_op: () =>
        new Promise((resolve) => {
          finish = () => resolve(mkOpened({ graphVersion: 1 }));
        }),
    });
    const view = render(Page);
    const branches = await screen.findByRole("region", { name: "Branches" });
    await within(branches).findByText("login");
    await fireEvent.keyDown(window, { key: "z", ctrlKey: true });
    expect(await screen.findByRole("status")).toHaveTextContent("Undid: Stage a.txt");

    await fireEvent.dblClick(within(branches).getByRole("button", { name: /login/ }));
    await emit("job", job({ id: 50, kind: "write", title: "Check out feature/login" }));

    const strip = () => view.container.querySelector(".view:not([hidden]) footer.strip") as HTMLElement;
    await vi.waitFor(() =>
      expect(within(strip()).getByRole("button", { name: /^Jobs:/ })).toHaveTextContent("Check out feature/login"),
    );
    expect(strip()).not.toHaveTextContent("Undid");

    finish();
    await emit("job", job({ id: 50, kind: "write", title: "Check out feature/login", state: "done", endedAt: 1 }));
    await vi.waitFor(() => expect(within(strip()).queryByRole("button", { name: /^Jobs:/ })).toBeNull());
  });

  it("the toolbar shows the repo, the branch, and ahead / behind on lit Pull / Push", async () => {
    app({
      launch_path: () => "C:/work/repo",
      branches: () => ({
        local: [{ name: "main", current: true, upstream: "origin/main", ahead: 2, behind: 1 }],
        remotes: [],
        fetched: Math.floor(Date.now() / 1000) - 300,
      }),
    });
    const view = render(Page);

    let toolbar!: HTMLElement;
    await vi.waitFor(() => {
      toolbar = view.container.querySelector(".view:not([hidden]) header.tb") as HTMLElement;
      expect(within(toolbar).getByRole("button", { name: /^Pull/ })).toHaveTextContent("Pull1");
    });
    expect(within(toolbar).getByRole("button", { name: /^Pull/ })).toHaveClass("pri");
    expect(within(toolbar).getByRole("button", { name: /^Push/ })).toHaveTextContent("Push2");
    expect(within(toolbar).getByRole("button", { name: /^Push/ })).toHaveClass("outline");
    expect(within(toolbar).getByRole("button", { name: "Open repository…" })).toHaveTextContent("repo");
    expect(view.container.querySelector(".view:not([hidden]) footer.strip")).toHaveTextContent(
      "2 1 against origin/main · fetched 5 min ago",
    );
  });

  it("names the open repo in the window title", async () => {
    const calls = app({ launch_path: () => "C:/work/repo" });
    render(Page);
    await screen.findByText("first commit");

    await vi.waitFor(() =>
      expect(calls.filter((c) => c.cmd === "plugin:window|set_title").at(-1)?.args).toEqual({
        label: "main",
        value: "repo · C:/work/repo — gitgud",
      }),
    );
  });

  it("calls out a detached HEAD in the toolbar", async () => {
    app({ launch_path: () => "C:/work/repo", repo_status: () => ({ ...STATUS, head: { kind: "detached", id: "abcdef1234" } }) });
    render(Page);

    expect(await screen.findByText("Detached HEAD at abcdef1")).toBeInTheDocument();
  });

  it("its Op log entry opens the panel", async () => {
    app({ launch_path: () => "C:/work/repo", op_log: () => [] });
    render(Page);
    await screen.findByText("first commit");

    await fireEvent.click(screen.getByRole("button", { name: "Op log" }));

    expect(await screen.findByRole("region", { name: "Op log" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Op log" })).toHaveAttribute("aria-pressed", "true");
  });
});

describe("start page: op log panel", () => {
  const ENTRY = { id: 7, time: 1_700_000_000, action: "Discard a.txt", undone: false, paths: ["a.txt"], movedHead: false, drift: null, reachable: true };
  const OLDER = { id: 6, time: 1_699_999_000, action: "Stage b.txt", undone: false, paths: [], movedHead: false, drift: null, reachable: true };

  it("Ctrl+3 opens it in the side pane and Ctrl+1 goes back", async () => {
    app({ launch_path: () => "C:/work/repo", op_log: () => [ENTRY] });
    render(Page);
    await screen.findByText("first commit");

    await fireEvent.keyDown(window, { key: "3", ctrlKey: true });
    expect(await screen.findByRole("region", { name: "Op log" })).toBeInTheDocument();
    expect(screen.queryByRole("form", { name: "Commit" })).not.toBeInTheDocument();

    await fireEvent.keyDown(window, { key: "1", ctrlKey: true });
    expect(screen.queryByRole("region", { name: "Op log" })).not.toBeInTheDocument();
    expect(screen.getByRole("form", { name: "Commit" })).toBeInTheDocument();
  });

  it("can leave Op log via its Close button, Sidebar Working copy, Escape, or WIP row", async () => {
    const WIP: Row = { ...ROW, id: "", shortId: "", subject: "Uncommitted changes", wip: true, labels: [] };
    app({
      launch_path: () => "C:/work/repo",
      open_repo: () => mkOpened({ rows: 2 }),
      graph_rows: () => [WIP, ROW],
      op_log: () => [ENTRY],
    });
    render(Page);
    await screen.findByText("first commit");

    await fireEvent.click(screen.getByRole("button", { name: "Op log" }));
    expect(await screen.findByRole("region", { name: "Op log" })).toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: "Back to working copy" }));
    expect(screen.queryByRole("region", { name: "Op log" })).not.toBeInTheDocument();
    expect(screen.getByRole("form", { name: "Commit" })).toBeInTheDocument();

    await fireEvent.click(screen.getByRole("button", { name: "Op log" }));
    expect(await screen.findByRole("region", { name: "Op log" })).toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: "Working copy" }));
    expect(screen.queryByRole("region", { name: "Op log" })).not.toBeInTheDocument();

    await fireEvent.click(screen.getByRole("button", { name: "Op log" }));
    expect(await screen.findByRole("region", { name: "Op log" })).toBeInTheDocument();
    await fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByRole("region", { name: "Op log" })).not.toBeInTheDocument();

    await fireEvent.click(screen.getByRole("button", { name: "Op log" }));
    expect(await screen.findByRole("region", { name: "Op log" })).toBeInTheDocument();
    await fireEvent.click(screen.getByText("Uncommitted changes"));
    expect(screen.queryByRole("region", { name: "Op log" })).not.toBeInTheDocument();
  });

  it("Ctrl+F opens find in the history; a match opens that commit; Esc closes it", async () => {
    const calls = app({
      launch_path: () => "C:/work/repo",
      graph_find: ({ inFiles }) => (inFiles ? [] : [0]),
    });
    render(Page);
    await screen.findByText("first commit");

    await fireEvent.keyDown(window, { key: "f", ctrlKey: true });
    const field = screen.getByRole("textbox", { name: "Find commits" });
    expect(field).toHaveFocus();
    await fireEvent.input(field, { target: { value: "first" } });

    expect(await screen.findByRole("region", { name: "Commit" })).toBeInTheDocument();
    expect(calls.find((c) => c.cmd === "graph_find")?.args).toEqual({ id: 1, query: "first" });
    await fireEvent.keyDown(field, { key: "Escape" });
    expect(screen.queryByRole("textbox", { name: "Find commits" })).not.toBeInTheDocument();
    expect(screen.getByRole("listbox", { name: "Commits" })).toHaveFocus();
  });

  it("Ctrl+2 puts focus on the graph rows", async () => {
    app({ launch_path: () => "C:/work/repo" });
    render(Page);
    await screen.findByText("first commit");

    await fireEvent.keyDown(window, { key: "2", ctrlKey: true });

    expect(screen.getByRole("listbox", { name: "Commits" })).toHaveFocus();
  });

  it("F6 and Shift+F6 move focus between sidebar, graph and inspector", async () => {
    app({ launch_path: () => "C:/work/repo" });
    render(Page);
    await screen.findByText("first commit");
    const graphRows = screen.getByRole("listbox", { name: "Commits" });

    await fireEvent.keyDown(window, { key: "F6" });
    expect(screen.getByRole("region", { name: "Branches" }).contains(document.activeElement)).toBe(true);
    await fireEvent.keyDown(window, { key: "F6" });
    expect(graphRows).toHaveFocus();
    await fireEvent.keyDown(window, { key: "F6" });
    expect(screen.getByRole("group", { name: "Working copy pane" })).toHaveFocus();
    await fireEvent.keyDown(window, { key: "F6", shiftKey: true });
    expect(graphRows).toHaveFocus();
  });

  it("Esc closes the commit detail; Ctrl+C on a commit row copies its hash", async () => {
    const writeText = vi.fn(async () => {});
    Object.defineProperty(navigator, "clipboard", { value: { writeText }, configurable: true });
    app({
      launch_path: () => "C:/work/repo",
    });
    render(Page);
    await fireEvent.click(await screen.findByText("first commit"));
    await screen.findByRole("region", { name: "Commit" });

    await fireEvent.keyDown(screen.getByRole("listbox", { name: "Commits" }), { key: "c", ctrlKey: true });
    expect(writeText).toHaveBeenCalledWith(ROW.id);
    expect(await screen.findByRole("status")).toHaveTextContent("Copied aaaaaaa");

    await fireEvent.keyDown(document.body, { key: "Escape" });
    expect(screen.queryByRole("region", { name: "Commit" })).not.toBeInTheDocument();
  });

  it("Restore on an older entry restores to before it and says so", async () => {
    const calls = app({
      launch_path: () => "C:/work/repo",
      op_log: () => [ENTRY, OLDER],
      revert_op: () => ({ opened: mkOpened(), action: "Stage b.txt" }),
    });
    render(Page);
    await screen.findByText("first commit");
    await fireEvent.click(screen.getByRole("button", { name: "Op log" }));

    await fireEvent.click(await screen.findByRole("button", { name: "Restore" }));

    expect(await screen.findByRole("status")).toHaveTextContent("Restored to before: Stage b.txt");
    expect(calls.find((c) => c.cmd === "revert_op")?.args).toEqual({ id: 1, target: { kind: "to", entry: 6 } });
  });

  it("Restore these files puts a discard back as a new action", async () => {
    const calls = app({
      launch_path: () => "C:/work/repo",
      op_log: () => [ENTRY],
      restore_files: () => mkOpened(),
    });
    render(Page);
    await screen.findByText("first commit");
    await fireEvent.keyDown(window, { key: "3", ctrlKey: true });

    const panel = await screen.findByRole("region", { name: "Op log" });
    await fireEvent.click(await within(panel).findByRole("button", { name: /Discard a\.txt/ }));
    const before = calls.filter((c) => c.cmd === "op_log").length;
    const states = calls.filter((c) => c.cmd === "repo_state").length;
    await fireEvent.click(screen.getByRole("button", { name: "Restore these files" }));

    await vi.waitFor(() => expect(calls.find((c) => c.cmd === "restore_files")?.args).toEqual({ id: 1, entry: 7 }));
    // The panel reloads; the toolbar's Undo label comes with the repo state.
    await vi.waitFor(() => expect(calls.filter((c) => c.cmd === "op_log").length).toBe(before + 1));
    expect(calls.filter((c) => c.cmd === "repo_state").length).toBe(states + 1);
  });

  it("Restore these files asks first on a pull, whose commits would stay", async () => {
    const PULL = { ...ENTRY, action: "Pull origin/main", paths: ["a.txt", "b.txt"], movedHead: true };
    const calls = app({ launch_path: () => "C:/work/repo", op_log: () => [PULL], restore_files: () => mkOpened() });
    const restored = () => calls.filter((c) => c.cmd === "restore_files");
    render(Page);
    await screen.findByText("first commit");
    await fireEvent.keyDown(window, { key: "3", ctrlKey: true });
    const panel = await screen.findByRole("region", { name: "Op log" });
    await fireEvent.click(await within(panel).findByRole("button", { name: /Pull origin/ }));

    const ask = async () => {
      await fireEvent.click(within(panel).getByRole("button", { name: "Restore these files" }));
      return screen.findByRole("dialog", { name: "Restore only the files of “Pull origin/main”?" });
    };
    const dialog = await ask();
    expect(dialog).toHaveTextContent("Restores 2 files to their state before this action. The commits it brought in stay in history");
    await fireEvent.click(within(dialog).getByRole("button", { name: /Cancel/ }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(restored()).toEqual([]);

    await fireEvent.click(within(await ask()).getByRole("button", { name: "Restore files" }));
    await vi.waitFor(() => expect(restored().map((c) => c.args)).toEqual([{ id: 1, entry: 7 }]));
  });

  it("the toolbar's Undo names the action it would undo", async () => {
    app({ launch_path: () => "C:/work/repo", op_log: () => [{ ...ENTRY, undone: true }, OLDER] });
    render(Page);

    expect(await screen.findByRole("button", { name: /^Undo: Stage b\.txt/ })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Redo" })).toHaveAttribute("title", "Redo: Discard a.txt (Ctrl+Y)");
  });
});

describe("start page: fetch", () => {
  const OPENED = mkOpened({ graphVersion: 1 });

  it("shows live progress, then refreshes when done", async () => {
    let finish!: () => void;
    const calls = app({
      launch_path: () => "C:/work/repo",
      fetch: () => new Promise((r) => (finish = () => r(OPENED))),
    });
    render(Page);
    await screen.findByText("first commit");

    await fireEvent.click(screen.getByRole("button", { name: "Fetch" }));
    expect(screen.getByRole("button", { name: "Fetch" })).toBeEnabled();

    const receiving = { phase: "Receiving objects", percent: 42, done: 42, total: 100, bytes: null, cancellable: true };
    await emit("job", job({ id: 60, title: "Fetch", progress: receiving }));
    await vi.waitFor(() =>
      expect(screen.getByRole("button", { name: /^Jobs:/ })).toHaveTextContent("42% Fetch · Receiving objects (42 / 100)"),
    );

    finish();
    await emit("job", job({ id: 60, title: "Fetch", state: "done", endedAt: 1 }));
    expect(await screen.findByRole("status")).toHaveTextContent("Fetched");
    expect(screen.queryByRole("button", { name: /^Jobs:/ })).not.toBeInTheDocument();
    expect(calls.find((c) => c.cmd === "fetch")?.args).toEqual({ id: 1 });
    await vi.waitFor(() => expect(calls.filter((c) => c.cmd === "graph_rows")).toHaveLength(2));
  });

  it("tells the backend which repo is shown and whether to download the upstream's LFS files", async () => {
    try {
      const calls = app({ launch_path: () => "C:/work/repo" });
      const { unmount } = render(Page);
      await screen.findByText("first commit");
      const shown = () => calls.filter((c) => c.cmd === "set_repo_shown" && (c.args as { shown: boolean }).shown).map((c) => c.args);
      expect(shown()).toEqual([{ id: 1, shown: true, lfsPrefetch: true }]);

      prefs.lfsPrefetch = false;
      await vi.waitFor(() => expect(shown().at(-1)).toEqual({ id: 1, shown: true, lfsPrefetch: false }));

      unmount();
      expect(calls.filter((c) => c.cmd === "set_repo_shown" && !(c.args as { shown: boolean }).shown).at(-1)?.args).toEqual({
        id: 1,
        shown: false,
      });
    } finally {
      prefs.lfsPrefetch = true;
    }
  });

  it("Ctrl+Shift+F starts a fetch", async () => {
    const calls = app({ launch_path: () => "C:/work/repo", fetch: () => OPENED });
    render(Page);
    await screen.findByText("first commit");

    await fireEvent.keyDown(window, { key: "F", ctrlKey: true, shiftKey: true });

    await vi.waitFor(() => expect(calls.some((c) => c.cmd === "fetch")).toBe(true));
  });

  it("Cancel in the jobs drawer stops it and says so, without an error", async () => {
    let reject!: (e: WireFailure) => void;
    const fetching = job({ id: 61, title: "Fetch" });
    const calls = app({
      launch_path: () => "C:/work/repo",
      fetch: () => new Promise((_, r) => (reject = r)),
      cancel_job: () => {
        reject({ kind: "cancelled", message: "cancelled" });
        return true;
      },
      job_detail: () => ({ job: fetching, files: [], log: [], logDropped: 0 }),
    });
    render(Page);
    await screen.findByText("first commit");
    await fireEvent.click(screen.getByRole("button", { name: "Fetch" }));
    await emit("job", fetching);

    await fireEvent.click(await screen.findByRole("button", { name: /^Jobs:/ }));
    const drawer = await screen.findByRole("region", { name: "Jobs" });
    await fireEvent.click(within(drawer).getByRole("button", { name: "Cancel" }));
    await emit("job", { ...fetching, state: "cancelled", endedAt: Date.now() });

    expect(await screen.findByRole("status")).toHaveTextContent("Fetch cancelled");
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(calls.find((c) => c.cmd === "cancel_job")?.args).toEqual({ id: 61 });
    await fireEvent.keyDown(window, { key: "j", ctrlKey: true });
    expect(screen.queryByRole("region", { name: "Jobs" })).not.toBeInTheDocument();
  });

  it("shows git's error when the fetch fails", async () => {
    app({
      launch_path: () => "C:/work/repo",
      fetch: () => {
        throw new Failure("fatal: unable to access 'https://example.invalid/': Could not resolve host", "unreachable", { host: "example.invalid" });
      },
    });
    render(Page);
    await screen.findByText("first commit");

    await fireEvent.click(screen.getByRole("button", { name: "Fetch" }));

    const banner = await screen.findByRole("alert");
    expect(banner).toHaveTextContent("Can't reach example.invalid");
    await fireEvent.click(within(banner).getByRole("button", { name: "Details" }));
    expect(banner).toHaveTextContent("Could not resolve host");
    expect(within(banner).getByRole("button", { name: "Retry fetch" })).toBeInTheDocument();
  });

  it("a second Fetch while one runs goes to the backend, which queues it", async () => {
    const calls = app({ launch_path: () => "C:/work/repo", fetch: () => new Promise(() => {}) });
    render(Page);
    await screen.findByText("first commit");
    await fireEvent.click(screen.getByRole("button", { name: "Fetch" }));
    await fireEvent.click(screen.getByRole("button", { name: "Fetch" }));

    expect(calls.filter((c) => c.cmd === "fetch")).toHaveLength(2);
  });
});

describe("start page: outside changes", () => {
  it("refreshes status and graph when the repo changes outside gitgud", async () => {
    let entries = STATUS.entries;
    let version = 0;
    const calls = app({
      launch_path: () => "C:/work/repo",
      repo_status: () => ({ ...STATUS, entries }),
      refresh_repo: () => mkOpened({ graphVersion: version }),
    });
    render(Page);
    await screen.findByText("first commit");

    entries = [...entries, { path: "outside.txt", kind: "untracked", index: null, worktree: null }];
    version = 1;
    await emit("repo-changed", { id: 1, changes: null });

    expect(await screen.findByText("outside.txt")).toBeInTheDocument();
    expect(calls.find((c) => c.cmd === "refresh_repo")?.args).toEqual({ id: 1 });
    await vi.waitFor(() => expect(calls.filter((c) => c.cmd === "graph_rows")).toHaveLength(2));
  });

  it("drops a slow refresh that a newer read overtook", async () => {
    let answerOld!: () => void;
    let reads = 0;
    const state = (read: number, entries: Status["entries"]) => ({ read, status: { ...STATUS, entries }, statusPending: false, merge: null, rebase: null, sequencer: null, undo: null, undoDrift: null, redo: null });
    app({
      launch_path: () => "C:/work/repo",
      refresh_repo: () => mkOpened(),
      revert_op: () => ({ opened: mkOpened(), action: "Stage new.txt" }),
      repo_state: () => {
        reads++;
        if (reads === 2) {
          // The outside change's read: answers last, with what the repo looked like before.
          return new Promise((resolve) => (answerOld = () => resolve(state(2, [{ path: "old.txt", kind: "untracked", index: null, worktree: null }]))));
        }
        return state(reads, reads === 1 ? STATUS.entries : [{ path: "new.txt", kind: "untracked", index: null, worktree: null }]);
      },
    });
    render(Page);
    await screen.findByText("first commit");

    await emit("repo-changed", { id: 1, changes: null });
    await vi.waitFor(() => expect(reads).toBe(2));
    await fireEvent.keyDown(window, { key: "y", ctrlKey: true });
    expect(await screen.findByText("new.txt")).toBeInTheDocument();

    answerOld();
    await new Promise((r) => setTimeout(r, 10));
    expect(screen.getByText("new.txt")).toBeInTheDocument();
    expect(screen.queryByText("old.txt")).not.toBeInTheDocument();
  });

  it("keeps the open commit open when a fetch rebuilds the graph", async () => {
    app({
      launch_path: () => "C:/work/repo",
      fetch: () => mkOpened({ graphVersion: 1 }),
      graph_row_of: () => 0,
    });
    render(Page);
    await fireEvent.click(await screen.findByText("first commit"));
    expect(await screen.findByRole("region", { name: "Commit" })).toBeInTheDocument();

    await fireEvent.click(screen.getByRole("button", { name: /Fetch/ }));

    expect(await screen.findByRole("status")).toHaveTextContent("Fetched");
    expect(screen.getByRole("region", { name: "Commit" })).toBeInTheDocument();
  });

  function fileHistoryApp() {
    return app({
      launch_path: () => "C:/work/repo",
      fetch: () => mkOpened({ graphVersion: 1 }),
      graph_find: ({ inFiles }) => (inFiles ? [] : [0]),
      graph_row_of: () => 0,
      commit_detail: () => commitDetail(ROW, { files: [{ path: "Assets/SystemStaticSettings.cs", change: "modified" }] }),
      file_diff: ({ path }) => ({ path, binary: false, hunks: [] }),
      file_history: () => [
        { id: ROW.id, shortId: ROW.shortId, subject: "first commit", author: "Ada", time: 1_700_000_000, change: "modified", path: "Assets/SystemStaticSettings.cs" },
      ],
    });
  }

  it("a background fetch with find open leaves a file's history open", async () => {
    fileHistoryApp();
    render(Page);
    await screen.findByText("first commit");
    await fireEvent.keyDown(window, { key: "f", ctrlKey: true });
    await fireEvent.input(screen.getByRole("textbox", { name: "Find commits" }), { target: { value: "first" } });
    await fireEvent.click(await screen.findByRole("button", { name: "File history" }));
    const history = { name: "File history and blame for Assets/SystemStaticSettings.cs" };
    expect(await screen.findByRole("region", history)).toBeInTheDocument();

    await fireEvent.click(screen.getByRole("button", { name: /Fetch/ }));

    expect(await screen.findByRole("status")).toHaveTextContent("Fetched");
    await new Promise((r) => setTimeout(r, 300));
    expect(screen.getByRole("region", history)).toBeInTheDocument();
  });

  it("a commit picked in a file's history opens and is selected in the graph", async () => {
    const calls = app({
      launch_path: () => "C:/work/repo",
      graph_row_of: () => 0,
      repo_status: () => ({
        root: "C:/work/repo",
        head: { kind: "branch", name: "master", id: ROW.id },
        entries: [{ path: "src/app.ts", index: null, worktree: "modified", kind: "tracked", binary: false, bytes: 40, conflicted: false }],
      }),
      file_diff: ({ path }) => ({ path, binary: false, hunks: [] }),
      file_history: () => [{ id: ROW.id, shortId: ROW.shortId, subject: "Touch app.ts", author: "Ada", time: 1_700_000_000, change: "modified", path: "src/app.ts" }],
    });
    render(Page);
    await fireEvent.click(await screen.findByTitle("src/app.ts"));
    await fireEvent.click(await screen.findByRole("button", { name: "File history" }));
    const row = () => screen.getByRole("option", { name: /first commit/ });
    expect(row()).toHaveAttribute("aria-selected", "false");

    await fireEvent.click(await screen.findByRole("button", { name: "Open commit" }));

    expect(await screen.findByRole("region", { name: "Commit" })).toBeInTheDocument();
    expect(calls.find((c) => c.cmd === "graph_row_of")?.args).toEqual({ id: 1, commit: ROW.id });
    await vi.waitFor(() => expect(row()).toHaveAttribute("aria-selected", "true"));
  });

  it("keeps the graph when only files changed", async () => {
    const calls = app({
      launch_path: () => "C:/work/repo",
      refresh_repo: () => mkOpened(),
    });
    render(Page);
    await screen.findByText("first commit");

    await emit("repo-changed", { id: 1, changes: null });

    await vi.waitFor(() => expect(calls.filter((c) => c.cmd === "repo_state")).toHaveLength(2));
    await new Promise((r) => setTimeout(r, 20));
    expect(calls.filter((c) => c.cmd === "graph_rows")).toHaveLength(1);
  });

  it("ignores changes to a repo that is not open", async () => {
    const calls = app({ launch_path: () => "C:/work/repo", refresh_repo: () => mkOpened({ id: 9, root: "", rows: 0 }) });
    render(Page);
    await screen.findByText("first commit");

    await emit("repo-changed", { id: 9, changes: null });
    await new Promise((r) => setTimeout(r, 20));

    expect(calls.some((c) => c.cmd === "refresh_repo")).toBe(false);
  });

  it("coalesces a burst into one refresh plus one follow-up", async () => {
    let release!: () => void;
    let refreshes = 0;
    const calls = app({
      launch_path: () => "C:/work/repo",
      refresh_repo: () => {
        refreshes++;
        return refreshes === 1
          ? new Promise((r) => (release = () => r(mkOpened())))
          : mkOpened();
      },
    });
    render(Page);
    await screen.findByText("first commit");

    for (let i = 0; i < 5; i++) {
      await emit("repo-changed", { id: 1, changes: null });
    }
    release();

    await vi.waitFor(() => expect(refreshes).toBe(2));
    await new Promise((r) => setTimeout(r, 20));
    expect(calls.filter((c) => c.cmd === "refresh_repo")).toHaveLength(2);
  });
});
