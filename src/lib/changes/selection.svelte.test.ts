import { describe, expect, it } from "vitest";
import { type FileRows, WorkingSelection } from "./selection.svelte";
import type { FileRef } from "./working";

const staged = (path: string): FileRef => ({ path, side: "staged" });
const changed = (path: string): FileRef => ({ path, side: "unstaged" });

function setup(order: FileRef[], onePane = false) {
  const rows: FileRows & { order: FileRef[] } = $state({ order, onePane, active: null });
  return { rows, selection: new WorkingSelection(rows) };
}

describe("WorkingSelection", () => {
  it("walks the files, starting at the first", () => {
    const { rows, selection } = setup([staged("a"), changed("b")]);
    selection.step(1);
    expect(rows.active).toEqual(staged("a"));
    selection.step(1);
    selection.step(1);
    expect(rows.active).toEqual(changed("b"));
  });

  it("goes on beside a staged file once it has left its list", () => {
    const [a, b, c] = ["a", "b", "c"].map(changed);
    const { rows, selection } = setup([a, b, c]);
    selection.only(b);
    selection.leaving(b, ["b"]);
    rows.order = [a, c];
    rows.active = null;
    selection.step(1);
    expect(rows.active).toEqual(c);
  });

  it("acts on every picked file of the side, in list order", () => {
    const files = [staged("s"), ...["a", "b", "c"].map(changed)];
    const { rows, selection } = setup(files);
    selection.click(changed("c"));
    selection.click(changed("a"), { ctrl: true });
    expect(selection.paths(changed("a"))).toEqual(["a", "c"]);
    selection.extend(1);
    expect(rows.active).toEqual(changed("b"));
    expect([...selection.keys]).toEqual(["unstaged:a", "unstaged:b"]);
  });

  it("forgets files that left the lists, and follows a file others select", () => {
    const { rows, selection } = setup(["a", "b", "c"].map(changed));
    selection.pick(["b", "a"]);
    expect(rows.active).toEqual(changed("b"));
    rows.order = [changed("b"), changed("c"), staged("a")];
    expect([...selection.keys]).toEqual(["unstaged:b"]);
    rows.active = changed("c");
    expect(selection.keys).toContain("unstaged:c");
    rows.active = changed("gone");
    expect(selection.keys.size).toBe(0);
  });

  it("says when none of the files is in the lists, and keeps the selection", () => {
    const { rows, selection } = setup([changed("a")]);
    selection.only(changed("a"));
    expect(selection.pick(["x"])).toBe(false);
    expect(rows.active).toEqual(changed("a"));
  });

  it("picks a folder's files, and stops comparing once one file is left", () => {
    const { selection } = setup(["a", "b", "c"].map(changed));
    selection.clickFolder(["a", "b"].map(changed), { ctrl: true });
    expect(selection.keys.size).toBe(2);
    selection.comparing = [];
    selection.click(changed("c"), { ctrl: true });
    expect(selection.comparing).not.toBeNull();
    selection.only(changed("c"));
    expect(selection.comparing).toBeNull();
  });
});
