import { cleanup, fireEvent, render, screen, within } from "@testing-library/svelte";
import { tick, type ComponentProps } from "svelte";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Branch, FileDiff, Overlap, Status } from "$lib/api";
import { paneLists } from "$lib/changes/rows";
import { changesFilterFor } from "$lib/changes/state.svelte";
import { prefs, setChangesView } from "$lib/prefs.svelte";
import { mockCommands } from "$lib/test/ipc";
import WorkingCopy from "./WorkingCopy.svelte";

vi.mock("$lib/changes/rows", async (original) => {
  const rows = await original<typeof import("$lib/changes/rows")>();
  return { ...rows, paneLists: vi.fn(rows.paneLists) };
});

const STATUS: Status = {
  root: "C:/r",
  head: { kind: "branch", name: "main" },
  entries: [
    { path: "both.txt", kind: "tracked", index: "modified", worktree: "modified" },
    { path: "stray.txt", kind: "untracked", index: null, worktree: null },
  ],
};

const hunk = (start: number) => ({
  oldStart: start,
  oldLines: 1,
  newStart: start,
  newLines: 1,
  lines: [
    { kind: "removed" as const, old: start, new: null, text: `old ${start}` },
    { kind: "added" as const, old: null, new: start, text: `new ${start}` },
  ],
});
const DIFF: FileDiff = { path: "both.txt", binary: false, hunks: [hunk(1), hunk(20)] };

const overlaps = (...paths: string[]): Overlap => ({
  against: ["origin/main"],
  files: paths.map((path) => ({
    path,
    risk: "wontMerge",
    on: "origin/main",
    trunk: false,
    authors: ["JG"],
    commits: 1,
    newest: 0,
    newestCommit: "c".repeat(40),
    dirty: false,
  })),
});

function setup() {
  mockCommands({ worktree_file_diff: ({ path }) => ({ ...DIFF, path }) });
  const props = {
    onstage: vi.fn(),
    onunstage: vi.fn(),
    ondiscard: vi.fn(),
    onhunk: vi.fn(),
    oncommit: vi.fn(async () => {}),
  };
  render(WorkingCopy, { repoId: 1, status: STATUS, revision: 0, branch: "main", ...props });
  return props;
}

const key = (init: KeyboardEventInit) => fireEvent.keyDown(window, init);

it("builds each pane's list once, for the arrow keys and the rows alike", () => {
  vi.mocked(paneLists).mockClear();
  setup();
  expect(vi.mocked(paneLists).mock.calls.map(([, pane]) => pane)).toEqual(["staged", "changes"]);
});

it("switches views with the panes on screen", async () => {
  setup();
  const drawn = () => screen.getAllByRole("list").map((l) => l.getAttribute("aria-label"));
  expect(drawn()).toEqual(["Staged", "Changes", "Untracked"]);
  for (const [view, lists] of [
    ["ticks", ["Changes"]],
    ["tree", ["Staged", "Changes"]],
    ["ticks", ["Changes"]],
    ["list", ["Staged", "Changes", "Untracked"]],
  ] as const) {
    setChangesView(view);
    await tick();
    expect(drawn(), view).toEqual(lists);
  }
});

describe("WorkingCopy in a short window (foldDiff)", () => {
  function setupFolded() {
    mockCommands({ worktree_file_diff: ({ path }) => ({ ...DIFF, path }) });
    render(WorkingCopy, {
      repoId: 1,
      status: STATUS,
      revision: 0,
      branch: "main",
      foldDiff: true,
      onstage: vi.fn(),
      onunstage: vi.fn(),
      ondiscard: vi.fn(),
      onhunk: vi.fn(),
      oncommit: vi.fn(async () => {}),
    });
    return screen.getByRole("group", { name: "Working copy pane" });
  }

  it("opens a clicked file's diff over the lists; Back and Esc return to them", async () => {
    const pane = setupFolded();
    expect(pane).toHaveClass("fold");
    expect(pane).not.toHaveClass("open");

    await fireEvent.click(screen.getByRole("button", { name: "stray.txt" }));
    expect(pane).toHaveClass("open");
    expect(await screen.findByRole("region", { name: "Unstaged changes in stray.txt" })).toBeInTheDocument();

    await fireEvent.click(screen.getByRole("button", { name: /^Files/ }));
    expect(pane).not.toHaveClass("open");

    await fireEvent.click(screen.getByRole("button", { name: "stray.txt" }));
    await key({ key: "Escape" });
    expect(pane).not.toHaveClass("open");
  });

  it("Esc closes the diff and stays in Changes: the tab doesn't get it", async () => {
    const tab = vi.fn();
    window.addEventListener("keydown", tab);
    const pane = setupFolded();
    await fireEvent.click(screen.getByRole("button", { name: "stray.txt" }));
    await fireEvent.keyDown(pane, { key: "Escape" });
    expect(pane).not.toHaveClass("open");
    expect(tab).not.toHaveBeenCalled();
    window.removeEventListener("keydown", tab);
  });

  it("arrow keys change the file without covering the lists", async () => {
    const pane = setupFolded();
    await key({ key: "ArrowDown" });
    expect(pane).not.toHaveClass("open");
  });
});

describe("WorkingCopy read mode", () => {
  const paneEl = () => screen.getByRole("group", { name: "Working copy pane" });

  it("a double-click gives the diff the lists' room; Files and Esc bring them back", async () => {
    setup();
    const row = screen.getByRole("button", { name: "stray.txt" });
    await fireEvent.click(row);
    expect(paneEl()).not.toHaveClass("reading");
    await fireEvent.dblClick(row);
    expect(paneEl()).toHaveClass("reading");
    expect(screen.queryByRole("button", { name: "Expand the diff" })).toBeNull();

    await fireEvent.click(screen.getByRole("button", { name: /^Files/ }));
    expect(paneEl()).not.toHaveClass("reading");

    await fireEvent.click(screen.getByRole("button", { name: "Expand the diff" }));
    expect(paneEl()).toHaveClass("reading");
    await key({ key: "Escape" });
    expect(paneEl()).not.toHaveClass("reading");
  });

  it("the arrow keys go on to the next file without leaving it", async () => {
    setup();
    await key({ key: "ArrowDown" });
    await fireEvent.click(await screen.findByRole("button", { name: "Expand the diff" }));
    await key({ key: "ArrowDown" });
    expect(await screen.findByRole("region", { name: "Unstaged changes in both.txt" })).toBeInTheDocument();
    expect(paneEl()).toHaveClass("reading");
  });
});

describe("WorkingCopy keys", () => {
  it("↑↓ walk the files down the Staged pane, then the Changes pane, and open each diff", async () => {
    setup();

    await key({ key: "ArrowDown" });
    expect(await screen.findByRole("region", { name: "Staged changes in both.txt" })).toBeInTheDocument();
    await key({ key: "ArrowDown" });
    expect(await screen.findByRole("region", { name: "Unstaged changes in both.txt" })).toBeInTheDocument();
    await key({ key: "ArrowDown" });
    expect(await screen.findByRole("region", { name: "Unstaged changes in stray.txt" })).toBeInTheDocument();
    await key({ key: "ArrowUp" });
    expect(await screen.findByRole("region", { name: "Unstaged changes in both.txt" })).toBeInTheDocument();
  });

  it("Space stages or unstages the selected file; Shift+⌫ discards an unstaged one", async () => {
    const { onstage, onunstage, ondiscard } = setup();

    await key({ key: "ArrowDown" });
    await key({ key: " " });
    await key({ key: "Backspace", shiftKey: true });
    await key({ key: "ArrowDown" });
    await key({ key: " " });
    await key({ key: "Backspace", shiftKey: true });

    expect(onunstage.mock.calls).toEqual([[["both.txt"]]]);
    expect(onstage.mock.calls).toEqual([[["both.txt"]]]);
    expect(ondiscard.mock.calls).toEqual([[["both.txt"]]]);
  });

  it("keeps the keyboard in the pane when the focused file leaves its list", async () => {
    mockCommands({ worktree_file_diff: ({ path }) => ({ ...DIFF, path }) });
    const props = { repoId: 1, revision: 0, branch: "main", onstage: vi.fn(), onunstage: vi.fn(), ondiscard: vi.fn(), onhunk: vi.fn(), oncommit: vi.fn() };
    const view = render(WorkingCopy, { ...props, status: STATUS });
    const row = screen.getByRole("button", { name: "stray.txt" });
    row.focus();
    await fireEvent.click(row);

    await view.rerender({ status: { ...STATUS, entries: [STATUS.entries[0]] } });

    await vi.waitFor(() => expect(screen.getByRole("group", { name: "Working copy pane" })).toContainElement(document.activeElement as HTMLElement));
  });

  it("A stages every change and untracked file; C focuses the message", async () => {
    const { onstage } = setup();

    await key({ key: "a" });
    await key({ key: "c" });

    expect(onstage).toHaveBeenCalledWith(["both.txt", "stray.txt"]);
    expect(screen.getByRole("textbox", { name: "Commit message" })).toHaveFocus();
  });

  const diffLine = (text: string) => (_: string, el: Element | null) => el?.tagName === "TD" && el.textContent === text;

  it("Alt+↓ moves to the next hunk, S stages it, ⌫ discards it", async () => {
    const { onhunk } = setup();
    await key({ key: "ArrowDown" });
    await key({ key: "ArrowDown" });
    await screen.findByText(diffLine("+new 20"));

    await key({ key: "ArrowDown", altKey: true });
    await key({ key: "s" });
    await key({ key: "Backspace" });
    await key({ key: "u" });

    expect(onhunk.mock.calls.map(([path, action, h]) => [path, action, h.oldStart])).toEqual([
      ["both.txt", "stage", 20],
      ["both.txt", "discard", 20],
    ]);
  });

  it("U unstages the hunk on the staged side", async () => {
    const { onhunk } = setup();
    await fireEvent.click(within(screen.getByRole("list", { name: "Staged" })).getByRole("button", { name: "both.txt" }));
    await screen.findByText(diffLine("+new 1"));

    await key({ key: "s" });
    await key({ key: "u" });

    expect(onhunk.mock.calls.map(([, action, h]) => [action, h.oldStart])).toEqual([["unstage", 1]]);
  });

  it("Space on a focused button presses that button instead", async () => {
    const { onstage, onunstage } = setup();
    await key({ key: "ArrowDown" });

    await fireEvent.keyDown(screen.getByRole("button", { name: "Stage all (Changes)" }), { key: " " });

    expect(onstage).not.toHaveBeenCalled();
    expect(onunstage).not.toHaveBeenCalled();
  });

  it("stays off while suspended (a dialog is open)", async () => {
    mockCommands({ worktree_file_diff: ({ path }) => ({ ...DIFF, path }) });
    const onstage = vi.fn();
    const ondiscard = vi.fn();
    render(WorkingCopy, {
      repoId: 1,
      status: STATUS,
      revision: 0,
      branch: "main",
      suspended: true,
      onstage,
      onunstage: vi.fn(),
      ondiscard,
      onhunk: vi.fn(),
      oncommit: vi.fn(async () => {}),
    });

    await fireEvent.click(within(screen.getByRole("list", { name: "Changes" })).getByRole("button", { name: "both.txt" }));
    await key({ key: "a" });
    await key({ key: "Backspace", shiftKey: true });

    expect(onstage).not.toHaveBeenCalled();
    expect(ondiscard).not.toHaveBeenCalled();
  });

  it("leaves keys alone when focus is somewhere else", async () => {
    const { onstage } = setup();
    const outside = document.createElement("button");
    document.body.append(outside);

    await fireEvent.keyDown(outside, { key: "a" });

    expect(onstage).not.toHaveBeenCalled();
    outside.remove();
  });

  it("supports Ctrl+click, Shift+click, Space batch stage, Shift+Backspace batch discard, and Esc collapse", async () => {
    const multiStatus: Status = {
      root: "C:/r",
      head: { kind: "branch", name: "main" },
      entries: [
        { path: "a.txt", kind: "tracked", index: null, worktree: "modified" },
        { path: "b.txt", kind: "tracked", index: null, worktree: "modified" },
        { path: "u.txt", kind: "untracked", index: null, worktree: null },
      ],
    };
    mockCommands({ worktree_file_diff: ({ path }) => ({ ...DIFF, path }) });
    const onstage = vi.fn();
    const ondiscard = vi.fn();
    render(WorkingCopy, {
      repoId: 1,
      status: multiStatus,
      revision: 0,
      branch: "main",
      onstage,
      onunstage: vi.fn(),
      ondiscard,
      onhunk: vi.fn(),
      oncommit: vi.fn(async () => {}),
    });

    await fireEvent.click(screen.getByRole("button", { name: "a.txt" }));
    await fireEvent.click(screen.getByRole("button", { name: "u.txt" }), { shiftKey: true });

    expect(screen.getByRole("group", { name: "Selected files" })).toHaveTextContent("Stage 3");
    await fireEvent.keyDown(screen.getByRole("button", { name: "u.txt" }), { key: " " });
    expect(onstage).toHaveBeenCalledWith(["a.txt", "b.txt", "u.txt"]);

    await key({ key: "Backspace", shiftKey: true });
    expect(ondiscard).toHaveBeenCalledWith(["a.txt", "b.txt", "u.txt"]);

    await key({ key: "Escape" });
    expect(screen.queryByRole("group", { name: "Selected files" })).not.toBeInTheDocument();

    // Ctrl+click adds b.txt alongside u.txt, then Stage 2 sends both in display order.
    await fireEvent.click(screen.getByRole("button", { name: "b.txt" }), { ctrlKey: true });
    await fireEvent.click(screen.getByRole("button", { name: "Stage 2" }));
    expect(onstage).toHaveBeenLastCalledWith(["b.txt", "u.txt"]);
  });
});

describe("WorkingCopy layout", () => {
  type Extra = Partial<ComponentProps<typeof WorkingCopy>>;
  function show(extra: Extra = {}, status: Status = STATUS) {
    mockCommands({ worktree_file_diff: ({ path }) => ({ ...DIFF, path }) });
    return render(WorkingCopy, {
      repoId: 1,
      status,
      revision: 0,
      branch: "main",
      onstage: vi.fn(),
      onunstage: vi.fn(),
      ondiscard: vi.fn(),
      onhunk: vi.fn(),
      oncommit: vi.fn(async () => {}),
      ...extra,
    });
  }

  it("names the branch and the repo root in its header", () => {
    show();

    expect(screen.getByTestId("head")).toHaveTextContent("main");
    expect(screen.getByTestId("head").closest(".ph")).toHaveAttribute("title", "C:/r");
  });

  it("names an unborn branch and calls out a detached HEAD", () => {
    const view = show({}, { ...STATUS, head: { kind: "unborn", name: "main" } });
    expect(screen.getByTestId("head")).toHaveTextContent("main (no commits yet)");
    view.unmount();

    show({}, { ...STATUS, head: { kind: "detached", id: "abc1234" } });
    expect(screen.getByTestId("head")).toHaveTextContent("detached at abc1234");
    expect(screen.getByTestId("head")).toHaveClass("detached");
  });

  it("keeps the diff area with nothing selected, and the key hints in the lane", () => {
    show({ onstash: vi.fn() });

    expect(screen.getByText("No file selected")).toBeInTheDocument();
    expect(screen.getByText("Pick a file to see its diff.")).toBeInTheDocument();
    expect(screen.getByText(/files · Space stage/)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Stash…" })).toBeInTheDocument();
  });

  it("puts notices in the lane, most urgent first, the rest behind +N", async () => {
    show({
      overlap: overlaps("both.txt"),
      metaIssues: [{ kind: "missingMeta", path: "Assets/A.cs", detail: "Missing .meta file for Assets/A.cs" }],
    });

    expect(screen.getByRole("status")).toHaveTextContent("Missing .meta file for Assets/A.cs");
    expect(screen.queryByText(/also changed on/)).not.toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: "1 more notice" }));
    expect(within(screen.getByRole("group", { name: "More notices" })).getByText("1 of your files also changed on origin/main")).toBeInTheDocument();
  });

  it("Show on the overlap line selects the files, or the remote's change when they're all committed", async () => {
    const onseechange = vi.fn();
    const { unmount } = show({ overlap: overlaps("both.txt", "gone.txt"), onseechange });
    await fireEvent.click(screen.getByRole("button", { name: "Show" }));
    const current = () => [...document.querySelectorAll("[data-file-row].sel, [data-file-row].current")].map((r) => r.textContent);
    expect(current().join()).toContain("both.txt");
    expect(onseechange).not.toHaveBeenCalled();
    unmount();

    const committed = overlaps("pushed-later.txt");
    show({ overlap: committed, onseechange });
    await fireEvent.click(screen.getByRole("button", { name: "Show" }));
    expect(onseechange).toHaveBeenCalledWith(committed.files[0]);
  });

  describe("with nothing to commit", () => {
    const branch = (over: Partial<Branch> = {}): Branch => ({ name: "main", current: true, upstream: "origin/main", ahead: 0, behind: 0, ...over });
    const clean = (props = {}) => show({ hasRemote: true, ...props }, { ...STATUS, entries: [] });

    it("says so once, with the last action, and shows no lists", () => {
      clean({ currentBranch: branch(), lastAction: 'Commit "Tune foam"' });
      expect(screen.getByText("All committed")).toBeInTheDocument();
      expect(screen.getByText("main is up to date with origin/main.")).toBeInTheDocument();
      expect(screen.getByText('Last action: Commit "Tune foam" · Ctrl+Z undoes it')).toBeInTheDocument();
      expect(screen.queryByText("No file selected")).not.toBeInTheDocument();
      expect(screen.queryByText(/files · Space stage/)).not.toBeInTheDocument();
      expect(screen.queryByRole("button", { name: /Push|Pull|Amend/ })).not.toBeInTheDocument();
    });

    it.each([
      [{ ahead: 1 }, "main has 1 commit origin doesn't have yet.", ["Push 1", "Amend last commit"]],
      [{ behind: 3 }, "origin/main has 3 commits you don't have yet.", ["Pull 3"]],
      [{ ahead: 2, behind: 1 }, "main has 2 commits origin doesn't have, and origin has 1 you don't.", ["Pull 1", "Amend last commit"]],
      [{ upstream: null }, "main is only on this PC so far.", ["Publish…", "Amend last commit"]],
    ])("offers the next step for %j", (over, line, buttons) => {
      clean({ currentBranch: branch(over) });
      const panel = screen.getByText("All committed").parentElement!;
      expect(within(panel).getByText(line)).toBeInTheDocument();
      expect(within(panel).getAllByRole("button").map((b) => b.textContent?.trim())).toEqual(buttons);
    });

    it("Amend last commit fills its message in and puts the cursor there", async () => {
      clean({ currentBranch: branch({ ahead: 1 }) });
      mockCommands({ head_commit_message: () => "Tune foam" });
      await fireEvent.click(screen.getByRole("button", { name: "Amend last commit" }));
      const box = screen.getByRole("textbox", { name: "Commit message" });
      expect(box).toHaveFocus();
      await vi.waitFor(() => expect(box).toHaveValue("Tune foam"));
    });

    it("invites a first commit in a repo without one", () => {
      show({}, { ...STATUS, entries: [], head: { kind: "unborn", name: "main" } });
      expect(screen.getByText("No commits yet")).toBeInTheDocument();
    });
  });

  it("points at what 'Stash and switch' left on this branch, never at other stashes", async () => {
    const stash = (index: number, branch: string, message: string) => ({ index, id: `${index}`, shortId: `${index}`, message, branch, time: 0, parentId: "" });
    const onstashselect = vi.fn();
    const onstashpop = vi.fn();
    const props = { repoId: 1, status: STATUS, revision: 0, branch: "main", onstashselect, onstashpop };
    const { rerender } = render(WorkingCopy, { ...props, stashes: [stash(0, "main", "wip"), stash(1, "topic", "before switching to main")] });
    expect(screen.queryByText(/Stashed here/)).toBeNull();

    await rerender({ stashes: [stash(0, "main", "wip"), stash(2, "main", "before switching to topic")] });
    expect(screen.getByText("Stashed here before switching to topic")).toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: "Show" }));
    await fireEvent.click(screen.getByRole("button", { name: "Pop" }));
    expect(onstashselect).toHaveBeenCalledWith(2);
    expect(onstashpop).toHaveBeenCalledWith(2);
  });

  it("suggests locking an unlocked LFS file in the lane once it's selected", async () => {
    const onlock = vi.fn();
    show(
      { onlock, locksSupported: true },
      { ...STATUS, entries: [{ path: "Hero.psd", kind: "tracked", index: null, worktree: "modified", lfs: true }] },
    );
    expect(screen.queryByText(/isn't locked yet/)).not.toBeInTheDocument();

    await fireEvent.click(screen.getByRole("button", { name: "Hero.psd" }));
    expect(screen.getByRole("status")).toHaveTextContent("This LFS asset isn't locked yet.");
    await fireEvent.click(within(screen.getByRole("status")).getByRole("button", { name: "Lock file" }));
    expect(onlock).toHaveBeenCalledWith("Hero.psd");
  });
});

describe("WorkingCopy views and filter (R20)", () => {
  afterEach(() => {
    setChangesView("list");
    changesFilterFor(STATUS.root).clear();
    changesFilterFor(STATUS.root).folds = new Map();
  });

  const entries: Status["entries"] = [
    { path: "Assets/Tests/A.cs", kind: "tracked", index: null, worktree: "modified" },
    { path: "Assets/Boat.cs", kind: "tracked", index: null, worktree: "modified" },
    { path: "README.md", kind: "tracked", index: "modified", worktree: null },
  ];
  const show = () => {
    mockCommands({ worktree_file_diff: ({ path }) => ({ ...DIFF, path }) });
    render(WorkingCopy, { repoId: 1, status: { ...STATUS, entries }, revision: 0, branch: "main", onstage: vi.fn(), oncommit: vi.fn(async () => {}) });
  };

  it("switches List / Tree / Ticks for every repo and remembers it; Ticks has one pane", async () => {
    show();
    expect(screen.getByRole("radio", { name: "List" })).toBeChecked();
    await fireEvent.click(screen.getByRole("radio", { name: "Tree" }));
    expect(prefs.changesView).toBe("tree");
    expect(localStorage.getItem("gitgud.changes.view")).toBe("tree");
    expect(screen.getByRole("button", { name: "Assets" })).toHaveAttribute("aria-expanded", "true");

    await fireEvent.click(screen.getByRole("radio", { name: "Ticks" }));
    expect(screen.queryByRole("region", { name: "Staged" })).toBeNull();
    expect(screen.getAllByRole("checkbox")).not.toHaveLength(0);
  });

  it("Ctrl+F in the working copy goes to the filter; the arrows then walk only what it shows", async () => {
    show();
    await fireEvent.click(screen.getByRole("button", { name: "Assets/Boat.cs" }));
    await fireEvent.keyDown(screen.getByRole("button", { name: "Assets/Boat.cs" }), { key: "f", ctrlKey: true });
    const field = screen.getByRole("textbox", { name: "Filter changed files" });
    expect(field).toHaveFocus();

    const changes = () => within(screen.getByRole("list", { name: "Changes" }));
    await fireEvent.input(field, { target: { value: "tests" } });
    expect(changes().queryByRole("button", { name: "Assets/Boat.cs" })).toBeNull();
    changes().getByRole("button", { name: "Assets/Tests/A.cs" }).focus();
    await key({ key: "ArrowDown" });
    expect(changes().getByRole("button", { name: "Assets/Tests/A.cs" })).toHaveAttribute("aria-pressed", "true");

    await fireEvent.keyDown(field, { key: "Escape" });
    expect(field).toHaveValue("");
    expect(changes().getByRole("button", { name: "Assets/Boat.cs" })).toBeInTheDocument();
  });

  it("keeps the repo's filter, and keeps filtering, after the pane closed and opened again", async () => {
    show();
    await fireEvent.input(screen.getByRole("textbox", { name: "Filter changed files" }), { target: { value: "boat" } });
    cleanup();

    show();
    const field = screen.getByRole("textbox", { name: "Filter changed files" });
    expect(field).toHaveValue("boat");
    expect(screen.getByRole("heading", { name: /^Changes 1 \/ 2/ })).toBeInTheDocument();
    await fireEvent.input(field, { target: { value: "tests" } });
    expect(within(screen.getByRole("list", { name: "Changes" })).getByRole("button", { name: "Assets/Tests/A.cs" })).toBeInTheDocument();
    expect(within(screen.getByRole("list", { name: "Changes" })).queryByRole("button", { name: "Assets/Boat.cs" })).toBeNull();
  });

  it("a type chip keeps only that type, until clicked again", async () => {
    show();
    await fireEvent.click(screen.getByRole("button", { name: ".md 1" }));
    expect(screen.getByRole("heading", { name: /^Changes 0 \/ 2/ })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "README.md" })).toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: ".md 1" }));
    expect(screen.getByRole("heading", { name: /^Changes 2/ })).toBeInTheDocument();
  });

  it("in a tree, Ctrl / Shift on a folder picks every file inside like the list does, opening its folds", async () => {
    const tree: Status["entries"] = [...entries, { path: "zed.txt", kind: "tracked", index: null, worktree: "modified" }];
    mockCommands({ worktree_file_diff: ({ path }) => ({ ...DIFF, path }) });
    const onstage = vi.fn();
    render(WorkingCopy, { repoId: 1, status: { ...STATUS, entries: tree }, revision: 0, branch: "main", onstage, oncommit: vi.fn(async () => {}) });
    await fireEvent.click(screen.getByRole("radio", { name: "Tree" }));
    await fireEvent.click(screen.getByRole("button", { name: "Tests" }));
    expect(screen.queryByRole("button", { name: "Assets/Tests/A.cs" })).toBeNull();

    await fireEvent.click(screen.getByRole("button", { name: "zed.txt" }));
    await fireEvent.click(screen.getByRole("button", { name: "Assets" }), { ctrlKey: true });
    expect(screen.getByRole("button", { name: "Tests" })).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByRole("button", { name: "Assets" })).toHaveAttribute("aria-expanded", "true");
    await fireEvent.click(screen.getByRole("button", { name: "Stage 3" }));
    expect(onstage).toHaveBeenLastCalledWith(["Assets/Tests/A.cs", "Assets/Boat.cs", "zed.txt"]);

    // Ctrl again takes the folder's files off; Shift picks the range from the anchor through the folder.
    await fireEvent.click(screen.getByRole("button", { name: "Assets" }), { ctrlKey: true });
    expect(screen.queryByRole("group", { name: "Selected files" })).toBeNull();
    await fireEvent.click(screen.getByRole("button", { name: "Assets/Boat.cs" }));
    await fireEvent.click(screen.getByRole("button", { name: "Tests" }), { shiftKey: true });
    await fireEvent.click(screen.getByRole("button", { name: "Stage 2" }));
    expect(onstage).toHaveBeenLastCalledWith(["Assets/Tests/A.cs", "Assets/Boat.cs"]);
  });
});

describe("WorkingCopy compare", () => {
  it("compares the picked files in the diff's place, first picked on the left, until one file is selected again", async () => {
    mockCommands({ worktree_file_diff: ({ path }) => ({ ...DIFF, path }) });
    const entries: Status["entries"] = [
      { path: "UI/new.png", kind: "untracked", index: null, worktree: null },
      { path: "UI/old.png", kind: "tracked", index: null, worktree: "deleted" },
      { path: "UI/hud.png", kind: "tracked", index: null, worktree: "modified" },
    ];
    render(WorkingCopy, { repoId: 1, status: { ...STATUS, entries }, revision: 0, branch: "main", onstage: vi.fn(), oncommit: vi.fn(async () => {}) });

    await fireEvent.click(screen.getByRole("button", { name: "UI/new.png" }));
    await fireEvent.click(screen.getByRole("button", { name: "UI/old.png" }), { ctrlKey: true });
    await fireEvent.click(screen.getByRole("button", { name: "UI/hud.png" }), { ctrlKey: true });
    await fireEvent.contextMenu(screen.getByRole("button", { name: "UI/old.png" }));
    await fireEvent.click(screen.getByRole("menuitem", { name: "Compare 3 files" }));

    const pane = screen.getByRole("region", { name: "Compare files" });
    const src = (alt: string) => decodeURIComponent(within(pane).getAllByAltText(alt)[0].getAttribute("src")!);
    expect(src("new.png")).toMatch(/path=UI\/new\.png&at=worktree/);
    expect(src("old.png")).toMatch(/path=UI\/old\.png&at=index/);

    await fireEvent.change(within(pane).getByRole("combobox", { name: "Compare with" }), { target: { value: "2" } });
    expect(src("hud.png")).toMatch(/path=UI\/hud\.png&at=worktree/);

    await fireEvent.click(screen.getByRole("button", { name: "UI/hud.png" }));
    expect(screen.queryByRole("region", { name: "Compare files" })).not.toBeInTheDocument();
  });
});
