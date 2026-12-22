import type { Entry, LfsLock, Side } from "$lib/api";
import { launchItems } from "$lib/launch";
import { grouped, type MenuContent, type MenuItem } from "$lib/menu";
import type { RepoTab } from "$lib/repo/context";
import { fileName, plural } from "$lib/text";
import { canCompare } from "$lib/viewers/route";
import { itemPaths, type ListTitle, type Row } from "./rows";

/** What a list's rows and its header do to their files; `all` is left out where there is no bulk action. */
export const VERBS: Record<ListTitle, { verb: string; all: string | null; side: Side | null }> = {
  Staged: { verb: "Unstage", all: "Unstage", side: "staged" },
  Changes: { verb: "Stage", all: "Stage", side: "unstaged" },
  Untracked: { verb: "Stage", all: "Stage", side: "unstaged" },
  Conflicts: { verb: "Mark resolved", all: null, side: null },
};

type Tab = Pick<RepoTab, "session" | "nav" | "actions" | "extras">;

const waiting = ({ session }: Tab) => (session.busy ? "another action is running" : null);

export interface FolderMenuOptions {
  title: ListTitle;
  /** The side its files are on; `null` in the Ticks pane, which has both. */
  side: Side | null;
  verb: string;
  /** Stages, unstages or resolves the folder's files, as `verb` says. */
  run: () => void;
  onfold?: (key: string, open: boolean) => void;
}

export function folderMenu(tab: Tab, row: Extract<Row, { kind: "dir" }>, { title, side, verb, run, onfold }: FolderMenuOptions): MenuContent {
  const { session, nav, actions } = tab;
  const { paths } = row;
  const why = waiting(tab);
  const files = plural(paths.length, "file");
  const stash: MenuItem = {
    label: `Stash only ${paths.length === 1 ? "this file" : `these ${paths.length} files`}…`,
    why,
    run: () => nav.openStashFiles(paths),
  };
  return {
    title: `${fileName(row.path)}/`,
    detail: files,
    items: grouped(
      [{ label: `${verb} ${files}`, why: title === "Conflicts" ? why : null, run }, ...(side ? [stash] : [])],
      [{ label: row.open ? "Fold" : "Unfold", run: () => onfold?.(row.key, !row.open) }],
      launchItems(session.root, row.path, session.reportError),
      side === "unstaged" ? [{ label: `Discard ${files}…`, danger: true, why, run: () => actions.discard(paths) }] : [],
    ),
  };
}

export interface FileMenuOptions {
  title: ListTitle;
  /** Every selected file of the row's side, when the row is one of several. */
  picked: string[] | null;
  lock?: LfsLock;
  /** Stages, unstages or resolves `paths`, as the row's side has it. */
  act: (paths: string[]) => void;
  oncompare?: (paths: string[], side: Side) => void;
}

export function fileMenu(tab: Tab, { item, side }: Extract<Row, { kind: "file" }>, { title, picked, lock, act, oncompare }: FileMenuOptions): MenuContent {
  const { session, nav, actions } = tab;
  const { entry } = item;
  const { path } = entry;
  const why = waiting(tab);
  const batch = picked ?? itemPaths(item);
  const count = picked ? ` ${picked.length}` : "";

  const work: MenuItem[] = [
    {
      label: `${side === "staged" ? "Unstage" : VERBS[title].verb}${count}`,
      hint: side ? "Space" : undefined,
      why: side ? null : why,
      run: () => act(batch),
    },
  ];
  if (side) {
    work.push({
      label: picked ? `Stash only these ${picked.length} files…` : "Stash only this file…",
      why,
      run: () => nav.openStashFiles(picked ?? [path]),
    });
  }

  const away: MenuItem[] =
    side === "unstaged"
      ? [{ label: picked ? `Discard${count}…` : "Discard changes…", hint: "Shift+⌫", danger: true, why, run: () => actions.discard(batch) }]
      : [];

  return {
    title: picked ? plural(picked.length, "file") : fileName(path),
    items: grouped(
      work,
      [...(side && picked && oncompare ? [compareItem(picked, side, oncompare)] : []), ...lookItems(tab, entry, side)],
      guardItems(tab, entry, lock),
      launchItems(session.root, path, session.reportError, { onDisk: onDisk(entry) }),
      away,
    ),
  };
}

const onDisk = (entry: Entry) => entry.worktree !== "deleted" && !(entry.index === "deleted" && entry.worktree === null);

function compareItem(picked: string[], side: Side, oncompare: (paths: string[], side: Side) => void): MenuItem {
  return { label: `Compare ${picked.length} files`, why: canCompare(picked) ? null : "not one kind", run: () => oncompare(picked, side) };
}

function lookItems({ session, nav }: Tab, { kind, path }: Entry, side: Side | null): MenuItem[] {
  if (kind === "untracked") {
    return [];
  }
  const items: MenuItem[] = [
    { label: "File history", run: () => nav.openFileHistory(path) },
    { label: "Blame", run: () => nav.openFileBlame(path) },
  ];
  if (side && session.status?.head.kind !== "unborn") {
    items.push({ label: "Compare with HEAD", run: () => nav.compareWithHead(path) });
  }
  return items;
}

/** Locking an LFS file, and ignoring an untracked one. */
function guardItems(tab: Tab, { kind, path, lfs }: Entry, lock: LfsLock | undefined): MenuItem[] {
  const { nav, actions, extras } = tab;
  const why = waiting(tab);
  const items: MenuItem[] = [];
  if (extras.locksSupported && lock) {
    items.push({ label: lock.ours ? "Unlock file" : "Force unlock…", danger: !lock.ours, why, run: () => actions.unlockFile(path, !lock.ours) });
  } else if (extras.locksSupported && lfs) {
    items.push({ label: "Lock file", why, run: () => actions.lockFile(path) });
  }
  if (kind === "untracked") {
    items.push({ label: "Ignore…", why, run: () => nav.openIgnore(path) });
  }
  return items;
}
