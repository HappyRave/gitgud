import { fireEvent, render, screen, within } from "@testing-library/svelte";
import type { ComponentProps } from "svelte";
import { describe, expect, it, vi } from "vitest";
import type { FileDiff, Status } from "$lib/api";
import { mockCommands } from "$lib/test/ipc";
import WorkingCopy from "./WorkingCopy.svelte";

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

    await fireEvent.click(screen.getByRole("button", { name: "Changes" }));
    expect(pane).not.toHaveClass("open");

    await fireEvent.click(screen.getByRole("button", { name: "stray.txt" }));
    await key({ key: "Escape" });
    expect(pane).not.toHaveClass("open");
  });

  it("arrow keys change the file without covering the lists", async () => {
    const pane = setupFolded();
    await key({ key: "ArrowDown" });
    expect(pane).not.toHaveClass("open");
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
    const onpull = vi.fn();
    show({
      onpull,
      overlap: {
        against: ["origin/main"],
        files: [
          {
            path: "both.txt",
            risk: "wontMerge",
            on: "origin/main",
            trunk: false,
            authors: ["JG"],
            commits: 1,
            newest: 0,
            newestCommit: "c".repeat(40),
            dirty: false,
          },
        ],
      },
      metaIssues: [{ kind: "missingMeta", path: "Assets/A.cs", detail: "Missing .meta file for Assets/A.cs" }],
    });

    expect(screen.getByRole("status")).toHaveTextContent("1 file changed on origin/main since you started.");
    expect(screen.queryByText(/Missing \.meta file/)).not.toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: "Pull now" }));
    expect(onpull).toHaveBeenCalledTimes(1);

    await fireEvent.click(screen.getByRole("button", { name: "1 more notice" }));
    expect(within(screen.getByRole("group", { name: "More notices" })).getByText(/Missing \.meta file/)).toBeInTheDocument();
  });

  it("suggests locking an unlocked LFS file in the lane once it's selected", async () => {
    const onlock = vi.fn();
    show(
      { onlock, locksSupported: true, lfsPatterns: ["*.psd"] },
      { ...STATUS, entries: [{ path: "Hero.psd", kind: "tracked", index: null, worktree: "modified" }] },
    );
    expect(screen.queryByText(/isn't locked yet/)).not.toBeInTheDocument();

    await fireEvent.click(screen.getByRole("button", { name: "Hero.psd" }));
    expect(screen.getByRole("status")).toHaveTextContent("This LFS asset isn't locked yet.");
    await fireEvent.click(within(screen.getByRole("status")).getByRole("button", { name: "Lock file" }));
    expect(onlock).toHaveBeenCalledWith("Hero.psd");
  });
});
