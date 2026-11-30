import { describe, expect, it } from "vitest";
import type { Hunk } from "$lib/api";
import { blocks } from "$lib/drawnBlocks.svelte";
import { blockOfHunk, diffRows } from "./rows";

const HUNK: Hunk = {
  oldStart: 1,
  oldLines: 2,
  newStart: 1,
  newLines: 2,
  lines: [
    { kind: "context", old: 1, new: 1, text: "a" },
    { kind: "removed", old: 2, new: null, text: "b" },
    { kind: "added", old: null, new: 2, text: "c" },
  ],
};

describe("diffRows", () => {
  it("leads each hunk with its header, then one row per line", () => {
    expect(diffRows([HUNK, HUNK], false).map((r) => (r.kind === "line" ? `${r.hunk}:${r.index}` : `h${r.hunk}`))).toEqual([
      "h0",
      "0:0",
      "0:1",
      "0:2",
      "h1",
      "1:0",
      "1:1",
      "1:2",
    ]);
  });

  it("pairs removed and added lines side by side when split", () => {
    const rows = diffRows([HUNK], true);
    expect(rows.map((r) => r.kind)).toEqual(["hunk", "pair", "pair"]);
    const changed = rows[2];
    expect(changed.kind === "pair" && [changed.pair.left?.text, changed.pair.right?.text]).toEqual(["b", "c"]);
  });
});

describe("blocks", () => {
  it("cuts rows into blocks of at most the size, in order", () => {
    expect(blocks([1, 2, 3, 4, 5], 2)).toEqual([[1, 2], [3, 4], [5]]);
    expect(blocks([], 2)).toEqual([]);
  });

  it("finds the block of a hunk's header", () => {
    const rows = diffRows([HUNK, HUNK, HUNK], false);
    expect(blockOfHunk(rows, 0, 4)).toBe(0);
    expect(blockOfHunk(rows, 1, 4)).toBe(1);
    expect(blockOfHunk(rows, 2, 4)).toBe(2);
    expect(blockOfHunk(rows, 9, 4)).toBe(-1);
  });
});
