import { prefs } from "$lib/prefs.svelte";

/** The splitters' thickness (`Splitter.svelte`). */
export const SPLIT_PX = 5;
const CHANGES_PX = 144;
const STAGED_PX = 88;
const COMMIT_LISTS_PX = 325;
const COMMIT_PX = 124;
const MIN_COMMIT_PX = 88;
export const MIN_LIST_PX = 60;

export const changesHeight = () => prefs.panes.workingChangesHeight ?? CHANGES_PX;
export const stagedHeight = () => prefs.panes.workingStagedHeight ?? STAGED_PX;
export const commitHeight = () => prefs.panes.commitHeight ?? COMMIT_PX;

/** The commit box's height after a drag: up to half the inspector, the diff giving way first. */
export function clampCommit(h: number, inspector: number): number {
  return Math.max(MIN_COMMIT_PX, Math.min(Math.floor(inspector / 2), Math.round(h)));
}

/** The commit view's card and file list, sized on their own (Max, 2026-12-02). */
export const commitListsHeight = () => prefs.panes.commitListsHeight ?? COMMIT_LISTS_PX;

/** A list pane's height after a drag, leaving `rest` pixels of the inspector to everything else. */
export function clampList(h: number, inspector: number, rest: number): number {
  return Math.max(MIN_LIST_PX, Math.min(Math.max(MIN_LIST_PX, inspector - rest), Math.round(h)));
}

/** Staged and Changes after the line between them moved `d` pixels from where a drag started: Changes
 * gives way first, then the diff, so the two lists may take up to `room` pixels together. */
export function moveStagedLine(start: { staged: number; changes: number }, d: number, room: number) {
  const staged = Math.max(MIN_LIST_PX, Math.min(Math.max(MIN_LIST_PX, room - MIN_LIST_PX), Math.round(start.staged + d)));
  const changes = Math.max(MIN_LIST_PX, Math.min(Math.max(MIN_LIST_PX, room - staged), start.changes + start.staged - staged));
  return { staged, changes };
}
