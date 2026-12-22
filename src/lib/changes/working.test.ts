import { describe, expect, it } from "vitest";
import type { Status } from "$lib/api";
import {
  applyFileClick,
  applyFolderClick,
  extendFileSelection,
  fileAfter,
  type FileRef,
  fileKey,
  fileOrder,
  pickedPaths,
  selectedPathsForSide,
  singleFileSelection,
  stageable,
  stepFile,
} from "./working";

const STATUS: Status = {
  root: "C:/r",
  head: { kind: "branch", name: "main" },
  entries: [
    { path: "both.txt", kind: "tracked", index: "modified", worktree: "modified" },
    { path: "c.txt", kind: "conflicted", index: null, worktree: null },
    { path: "new.txt", kind: "tracked", index: "added", worktree: null },
    { path: "stray.txt", kind: "untracked", index: null, worktree: null },
  ],
};

describe("fileOrder", () => {
  it("lists staged, then changed, then untracked files (the panes top to bottom); conflicts open no diff", () => {
    expect(fileOrder(STATUS)).toEqual([
      { path: "both.txt", side: "staged" },
      { path: "new.txt", side: "staged" },
      { path: "both.txt", side: "unstaged" },
      { path: "stray.txt", side: "unstaged" },
    ]);
  });
});

describe("stepFile", () => {
  const order = fileOrder(STATUS);

  it("starts at the first file", () => {
    expect(stepFile(order, null, 1)).toEqual(order[0]);
  });

  it("moves by side as well as path, and stops at the ends", () => {
    expect(stepFile(order, { path: "new.txt", side: "staged" }, 1)).toEqual({ path: "both.txt", side: "unstaged" });
    expect(stepFile(order, order[3], 1)).toEqual(order[3]);
    expect(stepFile(order, order[0], -1)).toEqual(order[0]);
  });

  it("restarts at the top when the selection is gone, and is null with no files", () => {
    expect(stepFile(order, { path: "gone.txt", side: "staged" }, 1)).toEqual(order[0]);
    expect(stepFile([], null, 1)).toBeNull();
  });
});

describe("stageable", () => {
  const entries: Status["entries"] = [
    ...STATUS.entries,
    { path: "gone.txt", kind: "tracked", index: "deleted", worktree: null },
  ];
  const all = entries.map((e) => e.path);

  it("leaves out files with nothing left to stage, a staged deletion above all", () => {
    expect(stageable(entries, all, new Map())).toEqual(["both.txt", "c.txt", "stray.txt"]);
  });

  it("counts a write on its way as landed", () => {
    const pending = new Map([
      ["stray.txt", { staged: true }],
      ["gone.txt", { staged: false }],
    ]);
    expect(stageable(entries, all, pending)).toEqual(["both.txt", "c.txt", "gone.txt"]);
  });
});

describe("fileAfter", () => {
  const order = fileOrder(STATUS);

  it("goes to the next file of the same list, else the one before", () => {
    expect(fileAfter(order, order[0], ["both.txt"])).toEqual({ path: "new.txt", side: "staged" });
    expect(fileAfter(order, order[1], ["new.txt"])).toEqual({ path: "both.txt", side: "staged" });
    expect(fileAfter(order, order[3], ["both.txt", "stray.txt"])).toBeNull();
    expect(fileAfter(order, order[3], ["both.txt", "stray.txt"], true)).toEqual({ path: "new.txt", side: "staged" });
  });
});

describe("multi-select helpers", () => {
  const MULTI: Status = {
    root: "C:/r",
    head: { kind: "branch", name: "main" },
    entries: [
      { path: "s1.txt", kind: "tracked", index: "added", worktree: null },
      { path: "a.txt", kind: "tracked", index: null, worktree: "modified" },
      { path: "b.txt", kind: "tracked", index: null, worktree: "modified" },
      { path: "u1.txt", kind: "untracked", index: null, worktree: null },
    ],
  };
  const order = fileOrder(MULTI);

  it("gives Ctrl+clicked files in the order they were picked", () => {
    let sel = applyFileClick(order, singleFileSelection(null), { path: "u1.txt", side: "unstaged" });
    sel = applyFileClick(order, sel, { path: "a.txt", side: "unstaged" }, { ctrl: true });
    sel = applyFileClick(order, sel, { path: "b.txt", side: "unstaged" }, { ctrl: true });
    expect(pickedPaths(sel.keys, "unstaged")).toEqual(["u1.txt", "a.txt", "b.txt"]);
    expect(pickedPaths(sel.keys, "staged")).toEqual([]);
  });

  it("toggles same-side items with Ctrl+click and resets when switching sides", () => {
    let sel = applyFileClick(order, singleFileSelection(null), { path: "a.txt", side: "unstaged" });
    sel = applyFileClick(order, sel, { path: "u1.txt", side: "unstaged" }, { ctrl: true });
    expect(selectedPathsForSide(order, sel.keys, "unstaged")).toEqual(["a.txt", "u1.txt"]);

    // Clicking an already selected item with Ctrl removes it and moves active.
    sel = applyFileClick(order, sel, { path: "u1.txt", side: "unstaged" }, { ctrl: true });
    expect(selectedPathsForSide(order, sel.keys, "unstaged")).toEqual(["a.txt"]);
    expect(sel.active).toEqual({ path: "a.txt", side: "unstaged" });

    // Deselecting the last item clears the selection.
    sel = applyFileClick(order, sel, { path: "a.txt", side: "unstaged" }, { ctrl: true });
    expect(sel.active).toBeNull();
    expect(sel.keys.size).toBe(0);

    // Ctrl+clicking across to staged resets to staged only.
    sel = applyFileClick(order, applyFileClick(order, sel, { path: "a.txt", side: "unstaged" }), { path: "s1.txt", side: "staged" }, { ctrl: true });
    expect([...sel.keys]).toEqual([fileKey("s1.txt", "staged")]);
  });

  it("selects contiguous ranges across Changes and Untracked with Shift+click and Shift+Arrow", () => {
    let sel = applyFileClick(order, singleFileSelection(null), { path: "a.txt", side: "unstaged" });
    sel = applyFileClick(order, sel, { path: "u1.txt", side: "unstaged" }, { shift: true });
    expect(selectedPathsForSide(order, sel.keys, "unstaged")).toEqual(["a.txt", "b.txt", "u1.txt"]);

    // Shrinking range back keeps anchor at a.txt.
    sel = extendFileSelection(order, sel, -1);
    expect(selectedPathsForSide(order, sel.keys, "unstaged")).toEqual(["a.txt", "b.txt"]);
  });

  it("Ctrl on a folder adds its files, again takes them off; Shift spans anchor to folder", () => {
    const folder = [order[1], order[2]];
    let sel = applyFileClick(order, singleFileSelection(null), { path: "u1.txt", side: "unstaged" });
    sel = applyFolderClick(order, sel, folder, { ctrl: true });
    expect(selectedPathsForSide(order, sel.keys, "unstaged")).toEqual(["a.txt", "b.txt", "u1.txt"]);

    sel = applyFolderClick(order, sel, folder, { ctrl: true });
    expect([...sel.keys]).toEqual([fileKey("u1.txt", "unstaged")]);
    expect(sel.active).toEqual({ path: "u1.txt", side: "unstaged" });

    // From u1.txt back over the folder; a folder on the other side starts afresh.
    sel = applyFolderClick(order, sel, [order[1]], { shift: true });
    expect(selectedPathsForSide(order, sel.keys, "unstaged")).toEqual(["a.txt", "b.txt", "u1.txt"]);
    sel = applyFolderClick(order, sel, [order[0]], { ctrl: true });
    expect([...sel.keys]).toEqual([fileKey("s1.txt", "staged")]);
  });

  it("takes a 9,000-file folder on and off, and steps past it, without freezing", () => {
    const big: FileRef[] = Array.from({ length: 9000 }, (_, i) => ({ path: `Assets/f${i}.txt`, side: "unstaged" }));
    const started = performance.now();
    let sel = applyFolderClick(big, singleFileSelection(null), big, { ctrl: true });
    expect(fileAfter(big, big[0], big.slice(0, 8999).map((f) => f.path))).toEqual(big[8999]);
    sel = applyFolderClick(big, sel, big, { ctrl: true });
    expect(sel.keys.size).toBe(0);
    expect(performance.now() - started).toBeLessThan(100);
  });
});
