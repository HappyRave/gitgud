import { getContext, setContext } from "svelte";

/** A few words on the file, or on what changed in it. */
export interface Fact {
  text: string;
  changed?: boolean;
  /** More of it, on hover. */
  title?: string;
}

/** Where a viewer meets the bar above it, which shows the file's name and the one expand button. */
export class ViewerSlot {
  /** Fills the window with the viewer shown, if one is. */
  fill = $state.raw<(() => void) | null>(null);
  /** Shown beside the file's name. */
  facts = $state.raw<Fact[]>([]);
}

const KEY = Symbol("viewer slot");

/** Called by the component holding both the file's bar and its viewer. */
export function provideViewerSlot() {
  setContext(KEY, new ViewerSlot());
}

/** For viewers with no such bar above them, inside a pane that has one. */
export function dropViewerSlot() {
  setContext(KEY, undefined);
}

export const getViewerSlot =(): ViewerSlot | undefined => getContext(KEY);
