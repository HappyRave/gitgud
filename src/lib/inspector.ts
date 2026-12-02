import { prefs } from "$lib/prefs.svelte";

/** The splitters' thickness (`Splitter.svelte`). */
export const SPLIT_PX = 5;
const CHANGES_PX = 200;
const STAGED_PX = 120;
export const MIN_LIST_PX = 60;

export const changesHeight = () => prefs.panes.workingChangesHeight ?? CHANGES_PX;
export const stagedHeight = () => prefs.panes.workingStagedHeight ?? STAGED_PX;

/** The Staged and Changes panes with the splitter between them: the commit view's lists take the same
 * height, so the diff starts at the same place in every inspector view. */
export const listsHeight = () => changesHeight() + SPLIT_PX + stagedHeight();

/** A list pane's height after a drag, leaving `rest` pixels of the inspector to everything else. */
export function clampList(h: number, inspector: number, rest: number): number {
  return Math.max(MIN_LIST_PX, Math.min(Math.max(MIN_LIST_PX, inspector - rest), Math.round(h)));
}
