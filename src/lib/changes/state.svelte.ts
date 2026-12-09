import { toggledSet } from "$lib/sets";
import { isEmptyQuery, parseFilter } from "./filter";

/** A repo's working-copy filter and folds: kept until cleared, for as long as the app runs (R20, Max 2026-12-09). */
export class ChangesFilter {
  text = $state("");
  exts = $state.raw<ReadonlySet<string>>(new Set());
  hideReviewed = $state(false);
  folds = $state.raw<ReadonlyMap<string, boolean>>(new Map());

  // Getters, not $derived: the first reader is a component, and a $derived made inside it dies with it.
  get query() {
    return parseFilter(this.text);
  }

  get active() {
    return !isEmptyQuery(this.query) || this.exts.size > 0 || this.hideReviewed;
  }

  toggleExt(ext: string) {
    this.exts = toggledSet(this.exts, ext);
  }

  setFold(key: string, open: boolean) {
    this.folds = new Map(this.folds).set(key, open);
  }

  clear() {
    this.text = "";
    this.exts = new Set();
    this.hideReviewed = false;
  }
}

const byRoot = new Map<string, ChangesFilter>();

export function changesFilterFor(root: string): ChangesFilter {
  let state = byRoot.get(root);
  if (!state) {
    state = new ChangesFilter();
    byRoot.set(root, state);
  }
  return state;
}
