import type { Entry, Side, StashEntry, Status } from "$lib/api";
import type { ImageAt } from "$lib/images";

export interface FileRef {
  path: string;
  side: Side;
}

/** Files that open a diff, in the order the working copy shows them: the Staged pane, then changes and untracked. */
export function fileOrder(status: Status): FileRef[] {
  const staged = status.entries.filter((e) => e.index).map((e) => ({ path: e.path, side: "staged" as const }));
  const changed = status.entries.filter((e) => e.worktree).map((e) => ({ path: e.path, side: "unstaged" as const }));
  const untracked = status.entries
    .filter((e) => e.kind === "untracked")
    .map((e) => ({ path: e.path, side: "unstaged" as const }));
  return [...staged, ...changed, ...untracked];
}

/** The `paths` that still have something to stage, counting a write on its way as landed: `git add`
 *  refuses a deletion that is already staged, and everything sent with it. */
export function stageable(entries: Entry[], paths: string[], pending: ReadonlyMap<string, { staged: boolean }>): string[] {
  const left = new Set(
    entries
      .filter((e) => {
        const going = pending.get(e.path);
        return going ? !going.staged : !!e.worktree || e.kind !== "tracked";
      })
      .map((e) => e.path),
  );
  return paths.filter((p) => left.has(p));
}

/** Where an arrow key goes once `leaving` have left `current`'s list: the next file there, else the one before. */
export function fileAfter(order: FileRef[], current: FileRef, leaving: readonly string[], anySide = false): FileRef | null {
  const at = order.findIndex((f) => f.path === current.path && f.side === current.side);
  const gone = new Set(leaving);
  const stays = (f: FileRef) => (anySide || f.side === current.side) && !gone.has(f.path);
  return order.slice(at + 1).find(stays) ?? order.slice(0, Math.max(0, at)).findLast(stays) ?? null;
}

/** The file `delta` rows from `current` (clamped); the first file when nothing is selected. */
export function stepFile(order: FileRef[], current: FileRef | null, delta: number): FileRef | null {
  if (order.length === 0) {
    return null;
  }
  const at = current ? order.findIndex((f) => f.path === current.path && f.side === current.side) : -1;
  if (at < 0) {
    return order[0];
  }
  return order[Math.max(0, Math.min(order.length - 1, at + delta))];
}

/** The version a row shows: staged files from the index, the rest from disk; a deleted file from before it went. */
export function rowVersion(entries: Entry[], path: string, side: Side): ImageAt {
  const entry = entries.find((e) => e.path === path);
  if (side === "staged") {
    return { at: entry?.index === "deleted" ? "head" : "index" };
  }
  return { at: entry?.worktree === "deleted" ? "index" : "worktree" };
}

export interface FileSelection {
  active: FileRef | null;
  anchor: FileRef | null;
  keys: Set<string>;
}

export function fileKey(path: string, side: Side): string {
  return `${side}:${path}`;
}

export function singleFileSelection(file: FileRef | null): FileSelection {
  if (!file) {
    return { active: null, anchor: null, keys: new Set() };
  }
  return { active: file, anchor: file, keys: new Set([fileKey(file.path, file.side)]) };
}

/** The selected paths on `side` in the order they were picked (a range: in list order). */
export function pickedPaths(keys: ReadonlySet<string>, side: Side): string[] {
  const prefix = fileKey("", side);
  return [...keys].filter((k) => k.startsWith(prefix)).map((k) => k.slice(prefix.length));
}

export function selectedPathsForSide(order: FileRef[], keys: ReadonlySet<string>, side: Side): string[] {
  return order.filter((f) => f.side === side && keys.has(fileKey(f.path, side))).map((f) => f.path);
}

export function applyFileClick(
  order: FileRef[],
  current: FileSelection,
  target: FileRef,
  mods?: { ctrl?: boolean; shift?: boolean },
): FileSelection {
  const key = fileKey(target.path, target.side);
  const ctrl = Boolean(mods?.ctrl);
  const shift = Boolean(mods?.shift);

  if (!ctrl && !shift) {
    return { active: target, anchor: target, keys: new Set([key]) };
  }

  const sameSide = current.active?.side === target.side;
  if (shift) {
    const anchor =
      current.anchor &&
      current.anchor.side === target.side &&
      order.some((f) => f.path === current.anchor!.path && f.side === current.anchor!.side)
        ? current.anchor
        : sameSide && current.active
          ? current.active
          : target;
    const aIdx = order.findIndex((f) => f.path === anchor.path && f.side === anchor.side);
    const tIdx = order.findIndex((f) => f.path === target.path && f.side === target.side);
    const next = ctrl && sameSide ? new Set(current.keys) : new Set<string>();
    if (aIdx >= 0 && tIdx >= 0) {
      const [lo, hi] = aIdx <= tIdx ? [aIdx, tIdx] : [tIdx, aIdx];
      for (let i = lo; i <= hi; i++) {
        if (order[i].side === target.side) {
          next.add(fileKey(order[i].path, order[i].side));
        }
      }
    } else {
      next.add(key);
    }
    return { active: target, anchor, keys: next };
  }

  if (!sameSide || current.keys.size === 0) {
    return { active: target, anchor: target, keys: new Set([key]) };
  }

  const next = new Set(current.keys);
  if (next.has(key)) {
    next.delete(key);
    if (next.size === 0) {
      return { active: null, anchor: null, keys: next };
    }
    const remaining = order.filter((f) => f.side === target.side && next.has(fileKey(f.path, f.side)));
    const wasActive = current.active?.path === target.path && current.active?.side === target.side;
    const active = wasActive ? (remaining[remaining.length - 1] ?? null) : current.active;
    const anchor =
      current.anchor && current.anchor.path === target.path && current.anchor.side === target.side ? active : current.anchor;
    return { active, anchor, keys: next };
  }

  next.add(key);
  return { active: target, anchor: target, keys: next };
}

/** Ctrl / Shift on a folder row: as if each of its `files` (in list order) was clicked; Ctrl takes them all off when all are on. */
export function applyFolderClick(
  order: FileRef[],
  current: FileSelection,
  files: FileRef[],
  mods: { ctrl?: boolean; shift?: boolean },
): FileSelection {
  if (files.length === 0) {
    return current;
  }
  const side = files[0].side;
  const own = files.filter((f) => f.side === side);
  const keys = own.map((f) => fileKey(f.path, side));
  const first = own[0];

  if (mods.shift) {
    const start = applyFileClick(order, current, first, mods);
    const end = applyFileClick(order, current, own[own.length - 1], mods);
    return { active: first, anchor: start.anchor, keys: new Set([...start.keys, ...end.keys]) };
  }

  const sameSide = current.active?.side === side && current.keys.size > 0;
  if (!sameSide) {
    return { active: first, anchor: first, keys: new Set(keys) };
  }
  if (keys.every((k) => current.keys.has(k))) {
    const clicked = new Set(keys);
    const next = new Set([...current.keys].filter((k) => !clicked.has(k)));
    if (next.size === 0) {
      return { active: null, anchor: null, keys: next };
    }
    const remaining = order.filter((f) => f.side === side && next.has(fileKey(f.path, side)));
    const gone = (f: FileRef | null) => !f || !next.has(fileKey(f.path, f.side));
    const active = gone(current.active) ? remaining[remaining.length - 1] : current.active;
    return { active, anchor: gone(current.anchor) ? active : current.anchor, keys: next };
  }
  return { active: first, anchor: first, keys: new Set([...current.keys, ...keys]) };
}

export function extendFileSelection(order: FileRef[], current: FileSelection, delta: -1 | 1): FileSelection {
  if (order.length === 0) {
    return { active: null, anchor: null, keys: new Set() };
  }
  if (!current.active) {
    return singleFileSelection(order[0]);
  }
  const side = current.active.side;
  const sideOrder = order.filter((f) => f.side === side);
  const idx = sideOrder.findIndex((f) => f.path === current.active!.path);
  if (idx < 0) {
    return singleFileSelection(order[0]);
  }
  const nextIdx = Math.max(0, Math.min(sideOrder.length - 1, idx + delta));
  const target = sideOrder[nextIdx];
  const anchor =
    current.anchor && current.anchor.side === side && sideOrder.some((f) => f.path === current.anchor!.path)
      ? current.anchor
      : current.active;
  const aIdx = sideOrder.findIndex((f) => f.path === anchor.path);
  const [lo, hi] = aIdx <= nextIdx ? [aIdx, nextIdx] : [nextIdx, aIdx];
  const keys = new Set<string>();
  for (let i = lo; i <= hi; i++) {
    keys.add(fileKey(sideOrder[i].path, side));
  }
  return { active: target, anchor, keys };
}

/** The newest stash "Stash and switch" made on `branch`, and where it was switching to. */
export function leftStash(stashes: StashEntry[], branch: string): { stash: StashEntry; to: string } | null {
  const stash = stashes.find((s) => s.branch === branch && s.leftFor);
  return stash?.leftFor ? { stash, to: stash.leftFor } : null;
}
