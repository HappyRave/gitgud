import type { Change, Entry, FileChange, FileStat, Side, Status } from "$lib/api";
import { fileName } from "$lib/text";
import { byName } from "$lib/tree";
import type { FileRef } from "./working";
import { extCounts, matchesFilter, type FilterQuery } from "./filter";

/** The one-letter mark of a file change, as git prints it. */
export const CHANGE_LETTER: Record<Change, string> = { added: "A", modified: "M", deleted: "D", typeChange: "T" };

/** The working copy's views (R20, Max 2026-12-09): today's list, a folder tree, one tree where ticked = staged. */
export type ChangesView = "list" | "tree" | "ticks";
export const CHANGES_VIEWS: readonly ChangesView[] = ["list", "tree", "ticks"];

/** Which pane: Staged, Changes, or the Ticks view's single pane. */
export type PaneKind = "staged" | "changes" | "all";
export type ListTitle = "Staged" | "Changes" | "Untracked" | "Conflicts";

/** One row's file, with its `.meta` folded in (R20 W3). */
export interface Item {
  entry: Entry;
  meta: Entry | null;
}

export type Row =
  | {
      kind: "file";
      item: Item;
      /** The side its diff opens on; `null` for a conflict. */
      side: Side | null;
      depth: number;
      /** The folder part, drawn muted ("" in a tree). */
      dir: string;
      name: string;
    }
  | {
      kind: "dir";
      /** Pane and folder path: what the fold state is kept under. */
      key: string;
      path: string;
      /** One name, or several joined when a folder holds only one folder ("Runtime/Scripts"). */
      name: string;
      depth: number;
      open: boolean;
      items: Item[];
      /** The folder's own `.meta` is folded into the row. */
      hasMeta: boolean;
      /** Every file inside, `.meta`s included: what the row stages or unstages. */
      paths: string[];
      added: number;
      removed: number;
      /** Every file inside changed only line endings: starts folded (R20 W4). */
      eolOnly: boolean;
    };

export interface PaneList {
  title: ListTitle;
  /** Files before the filter. */
  total: number;
  /** Files shown, `.meta`s included: what the header's Stage N / Unstage N act on. */
  paths: string[];
  rows: Row[];
}

export interface ChangeStatsBySide {
  staged: ReadonlyMap<string, FileStat>;
  unstaged: ReadonlyMap<string, FileStat>;
}

export interface PaneOptions {
  view: ChangesView;
  query: FilterQuery;
  exts: ReadonlySet<string>;
  stats: ChangeStatsBySide;
  /** Folders the user folded or opened, by row key; the rest use their default. */
  folds: ReadonlyMap<string, boolean>;
  /** Fold each `.meta` into its asset's row. */
  foldMeta: boolean;
  /** Folders start folded, for lists of thousands. */
  folded?: boolean;
}

export const NO_STATS: ChangeStatsBySide = { staged: new Map(), unstaged: new Map() };

export const itemPaths = (i: Item): string[] => (i.meta ? [i.entry.path, i.meta.path] : [i.entry.path]);

/** The side a file's diff opens on in a pane; in the Ticks view, its unstaged change when it has one. */
export function sideIn(entry: Entry, pane: PaneKind): Side | null {
  if (entry.kind === "conflicted") {
    return null;
  }
  if (pane === "staged") {
    return "staged";
  }
  if (pane === "changes") {
    return "unstaged";
  }
  return entry.worktree || entry.kind === "untracked" ? "unstaged" : "staged";
}

export function changeOn(entry: Entry, side: Side): Change | null {
  if (side === "staged") {
    return entry.index;
  }
  return entry.worktree ?? (entry.kind === "untracked" ? "added" : null);
}

/** Items for `entries`; a `.meta` whose asset is among them becomes part of the asset's row. */
export function foldMetas(entries: readonly Entry[], on = true): Item[] {
  const items = entries.map((entry) => ({ entry, meta: null as Entry | null }));
  if (!on) {
    return items;
  }
  const byPath = new Map(items.map((i) => [i.entry.path, i]));
  return items.filter((i) => {
    if (!i.entry.path.endsWith(".meta")) {
      return true;
    }
    const asset = byPath.get(i.entry.path.slice(0, -5));
    if (asset && !asset.entry.path.endsWith(".meta")) {
      asset.meta = i.entry;
      return false;
    }
    return true;
  });
}

/** The lists one pane draws, in order: the main list (always), then Untracked and Conflicts when they have files. */
export function paneLists(status: Pick<Status, "entries">, pane: PaneKind, o: PaneOptions): PaneList[] {
  const entries = status.entries;
  const conflicts = entries.filter((e) => e.kind === "conflicted");
  const sources: [ListTitle, Entry[]][] = [];
  if (pane === "staged") {
    sources.push(["Staged", entries.filter((e) => e.index)]);
  } else if (pane === "all") {
    sources.push(["Changes", entries.filter((e) => e.kind !== "conflicted")]);
  } else if (o.view === "list") {
    sources.push(["Changes", entries.filter((e) => e.worktree)], ["Untracked", entries.filter((e) => e.kind === "untracked")]);
  } else {
    sources.push(["Changes", entries.filter((e) => e.worktree || e.kind === "untracked")]);
  }
  if (pane !== "staged") {
    sources.push(["Conflicts", conflicts]);
  }
  const tree = o.view !== "list" || pane === "all";
  return sources
    .filter(([, list], i) => i === 0 || list.length > 0)
    .map(([title, list]) => {
      const shown = foldMetas(list, o.foldMeta).filter((item) => passes(item, pane, o));
      const rows = tree && title !== "Conflicts" ? treeRows(shown, pane, o) : listRows(shown, pane);
      return { title, total: list.length, paths: shown.flatMap(itemPaths), rows };
    });
}

function passes(item: Item, pane: PaneKind, o: PaneOptions): boolean {
  const path = item.entry.path;
  return matchesFilter(path, o.query, o.exts, () => {
    const side = sideIn(item.entry, pane) ?? "unstaged";
    const change = changeOn(item.entry, side);
    return {
      isNew: change === "added",
      isDeleted: change === "deleted",
      isModified: change === "modified" || change === "typeChange",
      isLfs: !!item.entry.lfs,
      eolOnly: statOf(o.stats, item.entry, pane)?.eolOnly ?? false,
    };
  });
}

/** The line counts a row shows: its pane's side of the file. */
export function statOf(stats: ChangeStatsBySide, entry: Entry, pane: PaneKind): FileStat | undefined {
  const side = sideIn(entry, pane);
  return side ? stats[side].get(entry.path) : undefined;
}

function listRows(items: Item[], pane: PaneKind): Row[] {
  return items.map((item) => {
    const cut = item.entry.path.lastIndexOf("/") + 1;
    return { kind: "file", item, side: sideIn(item.entry, pane), depth: 0, dir: item.entry.path.slice(0, cut), name: item.entry.path.slice(cut) };
  });
}

interface Node {
  name: string;
  path: string;
  dirs: Map<string, Node>;
  items: Item[];
  metas: Entry[];
}

/** What's inside a folder: its span of the tree's items and paths, and their totals. */
interface NodeSummary {
  items: [from: number, to: number];
  paths: [from: number, to: number];
  /** Folders' own `.meta`s inside, this one's included. */
  metas: number;
  added: number;
  removed: number;
  eolOnly: boolean;
}

/** Folders first, by name, then files; a folder holding only one folder joins it on one row. */
function treeRows(items: Item[], pane: PaneKind, o: PaneOptions): Row[] {
  const root: Node = { name: "", path: "", dirs: new Map(), items: [], metas: [] };
  for (const item of items) {
    const parts = item.entry.path.split("/");
    let node = root;
    for (let i = 0; i < parts.length - 1; i++) {
      let next = node.dirs.get(parts[i]);
      if (!next) {
        next = { name: parts[i], path: parts.slice(0, i + 1).join("/"), dirs: new Map(), items: [], metas: [] };
        node.dirs.set(parts[i], next);
      }
      node = next;
    }
    node.items.push(item);
  }
  if (o.foldMeta) {
    foldFolderMetas(root);
  }
  const summaries = new Map<Node, NodeSummary>();
  // Each folder's files side by side, so a row takes its own in one slice.
  const allItems: Item[] = [];
  const allPaths: string[] = [];
  const summarize = (node: Node): NodeSummary => {
    const firstItem = allItems.length;
    const firstPath = allPaths.length;
    let metas = node.metas.length;
    let added = 0;
    let removed = 0;
    let eolOnly = true;
    for (const meta of node.metas) {
      allPaths.push(meta.path);
    }
    for (const item of node.items) {
      allItems.push(item);
      allPaths.push(item.entry.path);
      if (item.meta) {
        allPaths.push(item.meta.path);
      }
      const s = statOf(o.stats, item.entry, pane);
      if (s && !s.binary && !s.eolOnly) {
        added += s.added;
        removed += s.removed;
      }
      eolOnly &&= s?.eolOnly === true && !item.meta;
    }
    for (const child of node.dirs.values()) {
      const cs = summarize(child);
      metas += cs.metas;
      added += cs.added;
      removed += cs.removed;
      eolOnly &&= cs.eolOnly;
    }
    eolOnly &&= allItems.length > firstItem && metas === 0;
    const summary: NodeSummary = {
      items: [firstItem, allItems.length],
      paths: [firstPath, allPaths.length],
      metas,
      added,
      removed,
      eolOnly,
    };
    summaries.set(node, summary);
    return summary;
  };
  summarize(root);
  const rows: Row[] = [];
  const walk = (node: Node, depth: number) => {
    for (const first of [...node.dirs.values()].sort((a, b) => byName(a.name, b.name))) {
      let dir = first;
      let name = first.name;
      while (dir.items.length === 0 && dir.metas.length === 0 && dir.dirs.size === 1) {
        dir = dir.dirs.values().next().value!;
        name += `/${dir.name}`;
      }
      const { items, paths, added, removed, eolOnly } = summaries.get(dir)!;
      const key = `${pane}:${dir.path}`;
      const open = o.folds.get(key) ?? (!eolOnly && !o.folded);
      rows.push({
        kind: "dir",
        key,
        path: dir.path,
        name,
        depth,
        open,
        items: allItems.slice(...items),
        hasMeta: dir.metas.length > 0,
        paths: allPaths.slice(...paths),
        added,
        removed,
        eolOnly,
      });
      if (open) {
        walk(dir, depth + 1);
      }
    }
    for (const item of [...node.items].sort((a, b) => byName(a.entry.path, b.entry.path))) {
      const path = item.entry.path;
      rows.push({ kind: "file", item, side: sideIn(item.entry, pane), depth, dir: "", name: fileName(path) });
    }
  };
  walk(root, 0);
  return rows;
}

/** A folder's own `.meta` (`Assets/Art.meta`) becomes part of the folder's row. */
function foldFolderMetas(node: Node) {
  node.items = node.items.filter((item) => {
    const path = item.entry.path;
    const child = path.endsWith(".meta") ? node.dirs.get(path.slice(path.lastIndexOf("/") + 1, -5)) : undefined;
    if (child && !item.meta) {
      child.metas.push(item.entry);
      return false;
    }
    return true;
  });
  for (const child of node.dirs.values()) {
    foldFolderMetas(child);
  }
}

/** The fold keys of folder `row` and of every folder under it on the way to `paths`, which it holds. */
export function foldersDownTo(row: Extract<Row, { kind: "dir" }>, paths: readonly string[]): Set<string> {
  const pane = row.key.slice(0, -row.path.length);
  const keys = new Set([row.key]);
  for (const path of paths) {
    for (let at = path.indexOf("/", row.path.length + 1); at > 0; at = path.indexOf("/", at + 1)) {
      keys.add(pane + path.slice(0, at));
    }
  }
  return keys;
}

/** The files the arrow keys walk, in drawn order, over the given panes' lists (folded folders skipped). */
export function visibleFiles(lists: readonly PaneList[]): FileRef[] {
  const out: FileRef[] = [];
  for (const list of lists) {
    for (const row of list.rows) {
      if (row.kind === "file" && row.side) {
        out.push({ path: row.item.entry.path, side: row.side });
      }
    }
  }
  return out;
}

/** The filter's type chips: file types of every changed file once (`.meta`s with their asset), most first. */
export function chipCounts(status: Pick<Status, "entries">, foldMeta: boolean): [string, number][] {
  return extCounts(foldMetas(status.entries, foldMeta).map((i) => i.entry.path));
}

/** A commit's or stash's files as entries of one side, so they draw like a working-copy pane. */
export const revisionEntries = (files: readonly FileChange[]): Entry[] =>
  files.map((f) => ({ path: f.path, kind: "tracked", index: f.change, worktree: null }));

export interface RevisionOptions {
  view: ChangesView;
  query: FilterQuery;
  exts: ReadonlySet<string>;
  stats: ReadonlyMap<string, FileStat>;
  folds: ReadonlyMap<string, boolean>;
  folded?: boolean;
}

/** A commit's or stash's files, listed or in folders (Ticks draws the tree), filtered, `.meta`s folded in (Max 2026-12-10). */
export function revisionList(entries: Entry[], o: RevisionOptions): PaneList {
  return paneLists({ entries }, "staged", {
    ...o,
    view: o.view === "list" ? "list" : "tree",
    stats: { staged: o.stats, unstaged: new Map() },
    foldMeta: true,
  })[0];
}
