import { cleanup, fireEvent, render, screen, within } from "@testing-library/svelte";
import { tick } from "svelte";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Branch, Drift, FileDiff, LfsLock, MetaIssue, Overlap, Reversion, StashEntry, Status } from "$lib/api";
import { paneLists } from "$lib/changes/rows";
import { changesFilterFor } from "$lib/changes/state.svelte";
import { prefs, setChangesView } from "$lib/prefs.svelte";
import { mockCommands } from "$lib/test/ipc";
import { fakeRepoTab } from "$lib/test/repoTab.svelte";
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

interface WorkingCopyOpts {
  repoId?: number;
  status?: Status;
  revision?: number;
  branch?: string;
  lastAction?: string | null;
  undoDrift?: Drift | null;
  metaIssues?: MetaIssue[];
  reversions?: Reversion[];
  locks?: LfsLock[];
  locksSupported?: boolean;
  overlap?: Overlap | null;
  pullAfterCommit?: boolean;
  currentBranch?: Branch | null;
  hasRemote?: boolean;
  stashes?: StashEntry[];
  foldDiff?: boolean;
  suspended?: boolean;
}

/** The working copy in a fake repo tab, whose actions the tests read. */
function mount(opts: WorkingCopyOpts = {}) {
  const repoId = opts.repoId ?? 1;
  const hasRemote = opts.hasRemote ?? false;
  const currentBranch = opts.currentBranch ?? null;
  const { tab, context } = fakeRepoTab({
    session: {
      id: repoId,
      opened: { id: repoId, root: (opts.status ?? STATUS).root } as never,
      status: opts.status ?? STATUS,
      revision: opts.revision ?? 0,
      branchName: opts.branch ?? "main",
      lastAction: opts.lastAction ?? null,
      undoDrift: opts.undoDrift ?? null,
    },
    extras: {
      metaIssues: opts.metaIssues ?? [],
      reversions: opts.reversions ?? [],
      locks: opts.locks ?? [],
      locksSupported: opts.locksSupported ?? false,
      currentBranch,
      branchData: hasRemote
        ? { local: currentBranch ? [currentBranch] : [], remotes: [{ name: "origin", branches: [] }], fetched: null }
        : null,
      hasRemote,
      stashList: opts.stashes ?? [],
    },
    actions: {
      pullAfterCommit: opts.pullAfterCommit ?? false,
    },
    watch: {
      radar: opts.overlap ?? null,
    },
  });
  const view = render(WorkingCopy, { props: { foldDiff: opts.foldDiff, suspended: opts.suspended }, context });
  return { view, tab, nav: tab.nav, actions: tab.actions };
}

function setup() {
  mockCommands({ file_diff: ({ path }) => ({ ...DIFF, path }), file_stamp: () => "same" });
  return mount().actions;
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
    mockCommands({ file_diff: ({ path }) => ({ ...DIFF, path }), file_stamp: () => "same" });
    mount({ foldDiff: true });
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
    const { stage, unstage, discard } = setup();

    await key({ key: "ArrowDown" });
    await key({ key: " " });
    await key({ key: "Backspace", shiftKey: true });
    await key({ key: "ArrowDown" });
    await key({ key: " " });
    await key({ key: "Backspace", shiftKey: true });

    expect(unstage.mock.calls).toEqual([[["both.txt"]]]);
    expect(stage.mock.calls).toEqual([[["both.txt"]]]);
    expect(discard.mock.calls).toEqual([[["both.txt"]]]);
  });

  it("keeps the keyboard in the pane when the focused file leaves its list", async () => {
    mockCommands({ file_diff: ({ path }) => ({ ...DIFF, path }), file_stamp: () => "same" });
    const { tab } = mount();
    const row = screen.getByRole("button", { name: "stray.txt" });
    row.focus();
    await fireEvent.click(row);

    tab.session.status = { ...STATUS, entries: [STATUS.entries[0]] };
    await tick();

    await vi.waitFor(() => expect(screen.getByRole("group", { name: "Working copy pane" })).toContainElement(document.activeElement as HTMLElement));
  });

  it("A stages every change and untracked file; C focuses the message", async () => {
    const { stage } = setup();

    await key({ key: "a" });
    await key({ key: "c" });

    expect(stage).toHaveBeenCalledWith(["both.txt", "stray.txt"]);
    expect(screen.getByRole("textbox", { name: "Commit message" })).toHaveFocus();
  });

  const diffLine = (text: string) => (_: string, el: Element | null) => el?.tagName === "TD" && el.textContent === text;

  it("Alt+↓ moves to the next hunk, S stages it, ⌫ discards it", async () => {
    const { hunk } = setup();
    await key({ key: "ArrowDown" });
    await key({ key: "ArrowDown" });
    await screen.findByText(diffLine("+new 20"));

    await key({ key: "ArrowDown", altKey: true });
    await key({ key: "s" });
    await key({ key: "Backspace" });
    await key({ key: "u" });

    expect(hunk.mock.calls.map(([path, action, h]) => [path, action, h.oldStart])).toEqual([
      ["both.txt", "stage", 20],
      ["both.txt", "discard", 20],
    ]);
  });

  it("U unstages the hunk on the staged side", async () => {
    const { hunk } = setup();
    await fireEvent.click(within(screen.getByRole("list", { name: "Staged" })).getByRole("button", { name: "both.txt" }));
    await screen.findByText(diffLine("+new 1"));

    await key({ key: "s" });
    await key({ key: "u" });

    expect(hunk.mock.calls.map(([, action, h]) => [action, h.oldStart])).toEqual([["unstage", 1]]);
  });

  it("Space on a focused button presses that button instead", async () => {
    const { stage, unstage } = setup();
    await key({ key: "ArrowDown" });

    await fireEvent.keyDown(screen.getByRole("button", { name: "Stage all (Changes)" }), { key: " " });

    expect(stage).not.toHaveBeenCalled();
    expect(unstage).not.toHaveBeenCalled();
  });

  it("stays off while suspended (a dialog is open)", async () => {
    mockCommands({ file_diff: ({ path }) => ({ ...DIFF, path }), file_stamp: () => "same" });
    const { stage, discard } = mount({ suspended: true }).actions;

    await fireEvent.click(within(screen.getByRole("list", { name: "Changes" })).getByRole("button", { name: "both.txt" }));
    await key({ key: "a" });
    await key({ key: "Backspace", shiftKey: true });

    expect(stage).not.toHaveBeenCalled();
    expect(discard).not.toHaveBeenCalled();
  });

  it("leaves keys alone when focus is somewhere else", async () => {
    const { stage } = setup();
    const outside = document.createElement("button");
    document.body.append(outside);

    await fireEvent.keyDown(outside, { key: "a" });

    expect(stage).not.toHaveBeenCalled();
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
    mockCommands({ file_diff: ({ path }) => ({ ...DIFF, path }), file_stamp: () => "same" });
    const { stage, discard } = mount({ status: multiStatus }).actions;

    await fireEvent.click(screen.getByRole("button", { name: "a.txt" }));
    await fireEvent.click(screen.getByRole("button", { name: "u.txt" }), { shiftKey: true });

    expect(screen.getByRole("group", { name: "Selected files" })).toHaveTextContent("Stage 3");
    await fireEvent.keyDown(screen.getByRole("button", { name: "u.txt" }), { key: " " });
    expect(stage).toHaveBeenCalledWith(["a.txt", "b.txt", "u.txt"]);

    await key({ key: "Backspace", shiftKey: true });
    expect(discard).toHaveBeenCalledWith(["a.txt", "b.txt", "u.txt"]);

    await key({ key: "Escape" });
    expect(screen.queryByRole("group", { name: "Selected files" })).not.toBeInTheDocument();

    // Ctrl+click adds b.txt alongside u.txt, then Stage 2 sends both in display order.
    await fireEvent.click(screen.getByRole("button", { name: "b.txt" }), { ctrlKey: true });
    await fireEvent.click(screen.getByRole("button", { name: "Stage 2" }));
    expect(stage).toHaveBeenLastCalledWith(["b.txt", "u.txt"]);
  });
});

describe("WorkingCopy layout", () => {
  type Extra = WorkingCopyOpts;
  function show(extra: Extra = {}, status: Status = STATUS) {
    mockCommands({ file_diff: ({ path }) => ({ ...DIFF, path }), file_stamp: () => "same" });
    const { view, tab, nav, actions } = mount({ ...extra, status });
    return { ...view, tab, nav, actions };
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
    show();

    expect(screen.getByText("No file selected")).toBeInTheDocument();
    expect(screen.getByText("Pick a file to see its diff.")).toBeInTheDocument();
    expect(screen.getByText(/^Space stage · A stage all/)).toBeInTheDocument();
  });

  it("puts notices in the lane, most urgent first, the rest behind +N", async () => {
    show({
      overlap: overlaps("both.txt"),
      metaIssues: [{ kind: "missingMeta", path: "Assets/A.cs", detail: "Missing .meta file for Assets/A.cs" }],
    });

    expect(screen.getByRole("status")).toHaveTextContent("Missing .meta file for Assets/A.cs");
    expect(screen.queryByText(/also changed on/)).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "1 more notice" })).toHaveTextContent("+1 more");
    await fireEvent.click(screen.getByRole("button", { name: "1 more notice" }));
    expect(within(screen.getByRole("group", { name: "More notices" })).getByText("1 of your files also changed on origin/main")).toBeInTheDocument();
  });

  it("warns first when staged files go back to an older version, until they leave the index", async () => {
    const undone = (subject: string, ...paths: string[]) => ({ commit: "d".repeat(40), shortId: "ddddddd", subject, author: "JG", paths });
    const { tab } = show({
      overlap: overlaps("both.txt"),
      reversions: [undone("Tweak horde", "both.txt"), undone("Older tweak", "unstaged-since.txt")],
    });
    const notice = screen.getByRole("status", { name: "Going back to an older version" });
    expect(notice).toHaveTextContent(`Older version both.txt undoes JG's "Tweak horde"`);

    await fireEvent.click(within(notice).getByRole("button", { name: "Show" }));
    expect(tab.nav.selectedFile).toEqual({ path: "both.txt", side: "staged" });

    tab.session.status = { ...STATUS, entries: [{ path: "both.txt", kind: "tracked", index: null, worktree: "modified" }] };
    await tick();
    expect(screen.queryByRole("status", { name: "Going back to an older version" })).toBeNull();
  });

  it("sums up older versions undoing several commits, and shows the commit when the filter hides the files", async () => {
    const entries = ["a.txt", "b.txt", "c.txt"].map((path) => ({ path, kind: "tracked" as const, index: "modified" as const, worktree: null }));
    const commit = "d".repeat(40);
    const { nav } = show(
      {
        reversions: [
          { commit, shortId: "ddddddd", subject: "Newest", author: "JG", paths: ["a.txt", "b.txt"] },
          { commit: "e".repeat(40), shortId: "eeeeeee", subject: "Older", author: "MM", paths: ["c.txt"] },
        ],
      },
      { ...STATUS, entries },
    );
    expect(screen.getByRole("status")).toHaveTextContent(`3 staged files undo JG's "Newest" and 1 more commit`);

    const filter = changesFilterFor(STATUS.root);
    filter.text = "nothing-like-it";
    await tick();
    await fireEvent.click(screen.getByRole("button", { name: "Show" }));
    expect(nav.revealInGraph).toHaveBeenCalledWith(commit);
    filter.clear();
  });

  it("Show on the overlap line selects the files, or the remote's change when they're all committed", async () => {
    const first = show({ overlap: overlaps("both.txt", "gone.txt") });
    await fireEvent.click(screen.getByRole("button", { name: "Show" }));
    const current = () => [...document.querySelectorAll("[data-file-row].sel, [data-file-row].current")].map((r) => r.textContent);
    expect(current().join()).toContain("both.txt");
    expect(first.nav.revealInGraph).not.toHaveBeenCalled();
    first.unmount();

    const committed = overlaps("pushed-later.txt");
    const { nav } = show({ overlap: committed });
    await fireEvent.click(screen.getByRole("button", { name: "Show" }));
    expect(nav.revealInGraph).toHaveBeenCalledWith(committed.files[0].newestCommit);
  });

  describe("with nothing to commit", () => {
    const branch = (over: Partial<Branch> = {}): Branch => ({ name: "main", current: true, upstream: "origin/main", ahead: 0, behind: 0, ...over });
    const clean = (props = {}) => show({ hasRemote: true, ...props }, { ...STATUS, entries: [] });

    it("doesn't promise an undo that can't work", () => {
      const undoDrift = { short: "", title: "", reason: "", time: null, changes: [], more: 0 };
      clean({ currentBranch: branch(), lastAction: "Stage a.txt", undoDrift });
      expect(screen.getByText("Last action: Stage a.txt")).toBeInTheDocument();
    });

    it("says so once, with the last action, and shows no lists", () => {
      clean({ currentBranch: branch(), lastAction: 'Commit "Tune foam"' });
      expect(screen.getByText("All committed")).toBeInTheDocument();
      expect(screen.getByText("main is up to date with origin/main.")).toBeInTheDocument();
      expect(screen.getByText('Last action: Commit "Tune foam" · Ctrl+Z undoes it')).toBeInTheDocument();
      expect(screen.queryByText("No file selected")).not.toBeInTheDocument();
      expect(screen.queryByText(/Space stage/)).not.toBeInTheDocument();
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
      mockCommands({ head_commit_message: () => ({ id: "h", message: "Tune foam" }) });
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
    const stash = (index: number, branch: string, message: string, leftFor?: string) => ({
      index,
      id: `${index}`,
      shortId: `${index}`,
      message,
      branch,
      time: 0,
      parentId: "",
      leftFor,
    });
    // Your own stash worded like gitgud's is still yours: only Rust's leftFor counts.
    const yours = stash(0, "main", "before switching to topic");
    const { tab, nav, actions } = mount({ stashes: [yours, stash(1, "topic", "before switching to main", "main")] });
    expect(screen.queryByText(/Stashed here/)).toBeNull();

    tab.extras.stashList = [yours, stash(2, "main", "before switching to topic", "topic")];
    await tick();
    expect(screen.getByText("Stashed here before switching to topic")).toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: "Show" }));
    await fireEvent.click(screen.getByRole("button", { name: "Pop" }));
    expect(nav.selectStashFromDrawer).toHaveBeenCalledWith(expect.objectContaining({ id: "2", index: 2 }));
    expect(actions.stashPop).toHaveBeenCalledWith(expect.objectContaining({ id: "2", index: 2 }));
  });

  it("suggests locking an unlocked LFS file in the lane once it's selected", async () => {
    const { actions } = show(
      { locksSupported: true },
      { ...STATUS, entries: [{ path: "Hero.psd", kind: "tracked", index: null, worktree: "modified", lfs: true }] },
    );
    expect(screen.queryByText(/isn't locked yet/)).not.toBeInTheDocument();

    await fireEvent.click(screen.getByRole("button", { name: "Hero.psd" }));
    expect(screen.getByRole("status")).toHaveTextContent("This LFS asset isn't locked yet.");
    await fireEvent.click(within(screen.getByRole("status")).getByRole("button", { name: "Lock file" }));
    expect(actions.lockFile).toHaveBeenCalledWith("Hero.psd");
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
    mockCommands({ file_diff: ({ path }) => ({ ...DIFF, path }), file_stamp: () => "same" });
    mount({ status: { ...STATUS, entries } });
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
    mockCommands({ file_diff: ({ path }) => ({ ...DIFF, path }), file_stamp: () => "same" });
    const { stage } = mount({ status: { ...STATUS, entries: tree } }).actions;
    await fireEvent.click(screen.getByRole("radio", { name: "Tree" }));
    await fireEvent.click(screen.getByRole("button", { name: "Tests" }));
    expect(screen.queryByRole("button", { name: "Assets/Tests/A.cs" })).toBeNull();

    await fireEvent.click(screen.getByRole("button", { name: "zed.txt" }));
    await fireEvent.click(screen.getByRole("button", { name: "Assets" }), { ctrlKey: true });
    expect(screen.getByRole("button", { name: "Tests" })).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByRole("button", { name: "Assets" })).toHaveAttribute("aria-expanded", "true");
    await fireEvent.click(screen.getByRole("button", { name: "Stage 3" }));
    expect(stage).toHaveBeenLastCalledWith(["Assets/Tests/A.cs", "Assets/Boat.cs", "zed.txt"]);

    // Ctrl again takes the folder's files off; Shift picks the range from the anchor through the folder.
    await fireEvent.click(screen.getByRole("button", { name: "Assets" }), { ctrlKey: true });
    expect(screen.queryByRole("group", { name: "Selected files" })).toBeNull();
    await fireEvent.click(screen.getByRole("button", { name: "Assets/Boat.cs" }));
    await fireEvent.click(screen.getByRole("button", { name: "Tests" }), { shiftKey: true });
    await fireEvent.click(screen.getByRole("button", { name: "Stage 2" }));
    expect(stage).toHaveBeenLastCalledWith(["Assets/Tests/A.cs", "Assets/Boat.cs"]);
  });
});

describe("WorkingCopy compare", () => {
  it("compares the picked files in the diff's place, first picked on the left, until one file is selected again", async () => {
    mockCommands({ file_diff: ({ path }) => ({ ...DIFF, path }), file_stamp: () => "same" });
    const entries: Status["entries"] = [
      { path: "UI/new.png", kind: "untracked", index: null, worktree: null },
      { path: "UI/old.png", kind: "tracked", index: null, worktree: "deleted" },
      { path: "UI/hud.png", kind: "tracked", index: null, worktree: "modified" },
    ];
    mount({ status: { ...STATUS, entries } });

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
