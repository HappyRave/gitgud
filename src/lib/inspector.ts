import { prefs } from "$lib/prefs.svelte";

/** The splitters' thickness (`Splitter.svelte`). */
export const SPLIT_PX = 5;
const CHANGES_PX = 200;
const STAGED_PX = 120;
export const MIN_LIST_PX = 60;

export const changesHeight = () => prefs.panes.workingChangesHeight ?? CHANGES_PX;
export const stagedHeight = () => prefs.panes.workingStagedHeight ?? STAGED_PX;

/** The commit view's card and file list, sized on their own (Max, 2026-12-02). */
export const commitListsHeight = () => prefs.panes.commitListsHeight ?? CHANGES_PX + SPLIT_PX + STAGED_PX;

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
