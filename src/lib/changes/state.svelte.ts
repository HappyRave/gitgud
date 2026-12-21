import { toggledSet } from "$lib/sets";
import { isEmptyQuery, parseFilter } from "./filter";

/** A repo's working-copy filter and folds: kept until cleared, for as long as the app runs (R20, Max 2026-12-09). */
export class ChangesFilter {
  text = $state("");
  exts = $state.raw<ReadonlySet<string>>(new Set());
  folds = $state.raw<ReadonlyMap<string, boolean>>(new Map());

  // Getters, not $derived: the first reader is a component, and a $derived made inside it dies with it.
  get query() {
    return parseFilter(this.text);
  }

  get active() {
    return !isEmptyQuery(this.query) || this.exts.size > 0;
  }

  toggleExt(ext: string) {
    this.exts = toggledSet(this.exts, ext);
  }

  setFold(key: string, open: boolean) {
    this.folds = new Map(this.folds).set(key, open);
  }

  openFolds(keys: Iterable<string>) {
    const next = new Map(this.folds);
    for (const key of keys) {
      next.set(key, true);
    }
    this.folds = next;
  }

  clear() {
    this.text = "";
    this.exts = new Set();
  }
}

const byRoot = new Map<string, ChangesFilter>();
const byRepo = new Map<number, ChangesFilter>();

function filterIn<K>(map: Map<K, ChangesFilter>, key: K): ChangesFilter {
  let state = map.get(key);
  if (!state) {
    state = new ChangesFilter();
    map.set(key, state);
  }
  return state;
}

export const changesFilterFor = (root: string) => filterIn(byRoot, root);

/** Commit and stash details' own filter and folds, kept across the revisions shown until cleared (Max 2026-12-10). */
export const revisionFilterFor = (repoId: number) => filterIn(byRepo, repoId);

export const forgetRevisionFilter = (repoId: number) => {
  byRepo.delete(repoId);
};
