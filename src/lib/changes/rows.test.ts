import { describe, expect, it } from "vitest";
import type { Entry, FileStat, Status } from "$lib/api";
import { parseFilter } from "./filter";
import { chipCounts, foldersDownTo, foldMetas, NO_STATS, paneLists, revisionEntries, revisionList, visibleFiles, type PaneOptions, type Row } from "./rows";

const mod = (path: string, index: Entry["index"] = null): Entry => ({ path, kind: "tracked", index, worktree: "modified" });
const staged = (path: string): Entry => ({ path, kind: "tracked", index: "modified", worktree: null });
const fresh = (path: string): Entry => ({ path, kind: "untracked", index: null, worktree: null });
const status = (entries: Entry[]): Status => ({ root: "C:/r", head: { kind: "branch", name: "main" }, entries });

const opts = (o: Partial<PaneOptions> = {}): PaneOptions => ({
  view: "tree",
  query: parseFilter(""),
  exts: new Set(),
  stats: NO_STATS,
  folds: new Map(),
  foldMeta: true,
  ...o,
});

/** Rows as "  dir/ 3" / "  file", indented two spaces per level. */
const draw = (rows: Row[]) =>
  rows.map((r) => "  ".repeat(r.depth) + (r.kind === "dir" ? `${r.name}/ ${r.paths.length}${r.open ? "" : " (folded)"}` : r.name));

const stat = (path: string, added: number, removed: number, eolOnly = false): FileStat => ({ path, added, removed, binary: false, eolOnly });

describe("working-copy rows", () => {
  it("folds a .meta into its asset's row, a lone .meta stays a row", () => {
    const items = foldMetas([fresh("A/B.cs"), fresh("A/B.cs.meta"), mod("A/C.png.meta")]);
    expect(items.map((i) => [i.entry.path, i.meta?.path ?? null])).toEqual([
      ["A/B.cs", "A/B.cs.meta"],
      ["A/C.png.meta", null],
    ]);
  });

  it("draws a tree: folders first, single-folder chains on one row, folder .metas in their folder", () => {
    const s = status([
      mod("Packages/manifest.json"),
      mod("Packages/com.x/Runtime/Scripts/Water.cs"),
      fresh("Assets/Tests.meta"),
      fresh("Assets/Tests/A.cs"),
      fresh("Assets/Tests/A.cs.meta"),
      mod("README.md"),
    ]);
    const [changes] = paneLists(s, "changes", opts());
    expect(draw(changes.rows)).toEqual([
      "Assets/Tests/ 3",
      "  A.cs",
      "Packages/ 2",
      "  com.x/Runtime/Scripts/ 1",
      "    Water.cs",
      "  manifest.json",
      "README.md",
    ]);
    const tests = changes.rows[0];
    expect(tests.kind === "dir" && tests.hasMeta).toBe(true);
    expect(tests.kind === "dir" && tests.paths).toEqual(["Assets/Tests.meta", "Assets/Tests/A.cs", "Assets/Tests/A.cs.meta"]);
  });

  it("sums lines per folder and starts a folder folded when all it holds is line endings", () => {
    const s = status([mod("Shaders/a.shader"), mod("Shaders/b.hlsl"), mod("Code/a.cs"), mod("Code/b.cs")]);
    const stats = {
      staged: new Map(),
      unstaged: new Map(
        [stat("Shaders/a.shader", 40, 40, true), stat("Shaders/b.hlsl", 9, 9, true), stat("Code/a.cs", 5, 1), stat("Code/b.cs", 2, 3)].map((f) => [f.path, f]),
      ),
    };
    const [changes] = paneLists(s, "changes", opts({ stats }));
    expect(draw(changes.rows)).toEqual(["Code/ 2", "  a.cs", "  b.cs", "Shaders/ 2 (folded)"]);
    const [code, , , shaders] = changes.rows;
    expect(code.kind === "dir" && [code.added, code.removed, code.eolOnly]).toEqual([7, 4, false]);
    expect(shaders.kind === "dir" && [shaders.added, shaders.eolOnly]).toEqual([0, true]);

    const opened = paneLists(s, "changes", opts({ stats, folds: new Map([["changes:Shaders", true], ["changes:Code", false]]) }))[0];
    expect(draw(opened.rows)).toEqual(["Code/ 2 (folded)", "Shaders/ 2", "  a.shader", "  b.hlsl"]);
  });

  it("gives each folder's row the files under it, .metas and nested folders included, folded or not", () => {
    const s = status([
      mod("A/One/x.cs"),
      mod("A/z.cs"),
      fresh("A/Two.meta"),
      fresh("A/Two/y.cs"),
      fresh("A/Two/y.cs.meta"),
      mod("B/b.cs"),
      mod("A/One/Deep/w.cs"),
    ]);
    const stats = { staged: new Map(), unstaged: new Map([stat("A/One/Deep/w.cs", 3, 1), stat("A/z.cs", 1, 0), stat("B/b.cs", 9, 9)].map((f) => [f.path, f])) };
    for (const folds of [new Map(), new Map([["changes:A", false]])]) {
      const dirs = paneLists(s, "changes", opts({ stats, folds }))[0].rows.flatMap((r) => (r.kind === "dir" ? [r] : []));
      const a = dirs.find((d) => d.path === "A")!;
      expect([...a.paths].sort()).toEqual(["A/One/Deep/w.cs", "A/One/x.cs", "A/Two.meta", "A/Two/y.cs", "A/Two/y.cs.meta", "A/z.cs"]);
      expect(a.items.map((i) => i.entry.path).sort()).toEqual(["A/One/Deep/w.cs", "A/One/x.cs", "A/Two/y.cs", "A/z.cs"]);
      expect([a.added, a.removed, a.hasMeta]).toEqual([4, 1, false]);
      expect(dirs.find((d) => d.path === "B")).toMatchObject({ paths: ["B/b.cs"], added: 9, removed: 9 });
      expect(dirs.length).toBe(folds.size ? 2 : 5);
    }
  });

  it("finds the folders to open from a folder's row down to files in it", () => {
    const s = status([mod("Assets/Art/Boats/Hull/a.png"), mod("Assets/Art/b.png"), mod("Assets/c.cs")]);
    const assets = paneLists(s, "changes", opts())[0].rows.find((r) => r.kind === "dir");
    expect(foldersDownTo(assets!, ["Assets/Art/Boats/Hull/a.png", "Assets/c.cs"])).toEqual(
      new Set(["changes:Assets", "changes:Assets/Art", "changes:Assets/Art/Boats", "changes:Assets/Art/Boats/Hull"]),
    );
  });

  it("filters every list, keeps counts of what was there, and Stage N takes what's shown", () => {
    const s = status([mod("Assets/Tests/A.cs"), fresh("Assets/Tests/B.cs"), fresh("Assets/Tests/B.cs.meta"), mod("Assets/Boat.cs"), staged("Assets/Tests/C.cs")]);
    const o = opts({ view: "list", query: parseFilter("tests") });
    const lists = paneLists(s, "changes", o);
    expect(lists.map((l) => [l.title, l.paths.length, l.total])).toEqual([
      ["Changes", 1, 2],
      ["Untracked", 2, 2],
    ]);
    expect(lists[1].paths).toEqual(["Assets/Tests/B.cs", "Assets/Tests/B.cs.meta"]);
    expect(paneLists(s, "staged", o)[0].paths).toEqual(["Assets/Tests/C.cs"]);
  });

  it("puts new files in the tree's folders and leaves the list view's Untracked list alone", () => {
    const s = status([mod("A/x.cs"), fresh("A/y.cs")]);
    expect(paneLists(s, "changes", opts()).map((l) => l.title)).toEqual(["Changes"]);
    expect(paneLists(s, "changes", opts({ view: "list" })).map((l) => l.title)).toEqual(["Changes", "Untracked"]);
  });

  it("gives the Ticks pane every file once, each opening the side it has changes on", () => {
    const s = status([mod("a.cs", "modified"), staged("b.cs"), fresh("c.cs"), { path: "d.cs", kind: "conflicted", index: null, worktree: null }]);
    const lists = paneLists(s, "all", opts());
    expect(lists.map((l) => l.title)).toEqual(["Changes", "Conflicts"]);
    expect(visibleFiles(lists)).toEqual([
      { path: "a.cs", side: "unstaged" },
      { path: "b.cs", side: "staged" },
      { path: "c.cs", side: "unstaged" },
    ]);
  });

  it("walks only what's drawn: folded folders and filtered files are skipped", () => {
    const s = status([mod("A/a.cs"), mod("B/b.cs")]);
    const lists = paneLists(s, "changes", opts({ folds: new Map([["changes:A", false]]) }));
    expect(visibleFiles(lists)).toEqual([{ path: "B/b.cs", side: "unstaged" }]);
  });

  it("counts chips once per changed file, .metas with their asset", () => {
    const s = status([mod("a.cs", "modified"), fresh("b.fbx"), fresh("b.fbx.meta"), mod("c.png.meta")]);
    expect(chipCounts(s, true)).toEqual([["cs", 1], ["fbx", 1], ["meta", 1]]);
  });
});

describe("revision rows", () => {
  const files = [
    { path: "Assets/A.cs", change: "added" as const },
    { path: "Assets/A.cs.meta", change: "added" as const },
    { path: "Assets/B.cs", change: "deleted" as const },
    { path: "README.md", change: "modified" as const },
  ];
  const o = { query: parseFilter(""), exts: new Set<string>(), folds: new Map(), stats: new Map([["Assets/A.cs", stat("Assets/A.cs", 5, 0)]]) };

  it("draws a commit's files as a tree, Ticks included, with its line counts", () => {
    const list = revisionList(revisionEntries(files), { ...o, view: "ticks" });
    expect(draw(list.rows)).toEqual(["Assets/ 3", "  A.cs", "  B.cs", "README.md"]);
    expect(list.rows[0]).toMatchObject({ added: 5, removed: 0 });
  });

  it("lists them flat and filters with is: words over each file's change", () => {
    const list = revisionList(revisionEntries(files), { ...o, view: "list", query: parseFilter("is:del") });
    expect(list.rows.map((r) => (r.kind === "file" ? r.item.entry.path : r.path))).toEqual(["Assets/B.cs"]);
    expect(list.total).toBe(4);
  });

  it("starts folded when asked, and opens what was unfolded by hand", () => {
    const folded = { ...o, view: "tree" as const, folded: true };
    expect(draw(revisionList(revisionEntries(files), folded).rows)).toEqual(["Assets/ 3 (folded)", "README.md"]);
    const opened = revisionList(revisionEntries(files), { ...folded, folds: new Map([["staged:Assets", true]]) });
    expect(opened.rows).toHaveLength(4);
  });

  it("stays quick on a 150,000-file comparison", () => {
    const many = Array.from({ length: 150_000 }, (_, i) => ({ path: `Assets/One/S${i % 700}/file${i}.asset`, change: "modified" as const }));
    const started = performance.now();
    const list = revisionList(revisionEntries(many), { ...o, view: "tree", folded: true });
    expect(list.rows).toMatchObject([{ name: "Assets/One", open: false }]);
    expect(performance.now() - started).toBeLessThan(2500);
  });
});
