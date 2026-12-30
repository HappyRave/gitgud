import type { PickedFile } from "$lib/compare/files";
import {
  applyFileClick,
  applyFolderClick,
  extendFileSelection,
  fileAfter,
  fileKey,
  selectedPathsForSide,
  singleFileSelection,
  stepFile,
  type FileRef,
  type FileSelection,
} from "./working";

/** The rows a selection is made in. */
export interface FileRows {
  readonly order: FileRef[];
  /** One pane holds both sides: a staged file stays in its place. */
  readonly onePane: boolean;
  /** The file whose diff shows; others set it too. */
  active: FileRef | null;
}

const EMPTY_KEYS: ReadonlySet<string> = new Set();

/** The files picked in the working copy's lists, which staging and discarding act on. */
export class WorkingSelection {
  /** Files shown side by side, until the selection is one file again. */
  comparing = $state.raw<PickedFile[] | null>(null);

  readonly #rows: FileRows;
  #anchor: FileRef | null = null;
  #picked = $state.raw<ReadonlySet<string>>(new Set());
  /** The file an arrow key goes to once the staged one has left its list. */
  #resume: FileRef | null = null;

  /** The picked files still in the lists, the active one always among them. */
  readonly keys: ReadonlySet<string> = $derived.by(() => {
    const { active, order } = this.#rows;
    if (!active || order.length === 0) {
      return EMPTY_KEYS;
    }
    const activeKey = fileKey(active.path, active.side);
    if (this.#picked.size <= 1) {
      return order.some((f) => f.path === active.path && f.side === active.side)
        ? new Set([activeKey])
        : EMPTY_KEYS;
    }
    const shown = new Set(order.map((f) => fileKey(f.path, f.side)));
    if (!shown.has(activeKey)) {
      return EMPTY_KEYS;
    }
    const out = new Set<string>();
    const prefix = fileKey("", active.side);
    for (const k of this.#picked) {
      if (k.startsWith(prefix) && shown.has(k)) {
        out.add(k);
      }
    }
    out.add(activeKey);
    return out;
  });

  constructor(rows: FileRows) {
    this.#rows = rows;
  }

  #apply({ active, anchor, keys }: FileSelection) {
    this.#resume = null;
    this.#rows.active = active;
    this.#anchor = anchor;
    this.#picked = keys;
    if (keys.size < 2) {
      this.comparing = null;
    }
  }

  get #now(): FileSelection {
    return { active: this.#rows.active, anchor: this.#anchor, keys: new Set(this.keys) };
  }

  only(file: FileRef | null) {
    this.#apply(singleFileSelection(file));
  }

  click(file: FileRef, mods?: { ctrl?: boolean; shift?: boolean }) {
    this.#apply(applyFileClick(this.#rows.order, this.#now, file, mods));
  }

  clickFolder(files: FileRef[], mods: { ctrl?: boolean; shift?: boolean }) {
    this.#apply(applyFolderClick(this.#rows.order, this.#now, files, mods));
  }

  step(delta: 1 | -1) {
    const { active, order, onePane } = this.#rows;
    const resume = active ? null : this.#resume;
    const back = resume && order.find((f) => f.path === resume.path && (onePane || f.side === resume.side));
    this.only(back ?? stepFile(order, active, delta));
  }

  extend(delta: 1 | -1) {
    this.#apply(extendFileSelection(this.#rows.order, this.#now, delta));
  }

  /** Picks those of `paths` in the lists, showing the first; false when none is. */
  pick(paths: string[]): boolean {
    const rank = new Map<string, number>();
    for (let i = 0; i < paths.length; i++) {
      if (!rank.has(paths[i])) {
        rank.set(paths[i], i);
      }
    }
    const files = this.#rows.order
      .filter((f) => rank.has(f.path))
      .sort((a, b) => rank.get(a.path)! - rank.get(b.path)!);
    const first = files.at(0);
    if (!first) {
      return false;
    }
    const keys = new Set(files.filter((f) => f.side === first.side).map((f) => fileKey(f.path, f.side)));
    this.#apply({ active: first, anchor: first, keys });
    return true;
  }

  /** The picked paths on the active file's side, in list order. */
  paths({ path, side }: FileRef): string[] {
    const picked = selectedPathsForSide(this.#rows.order, this.keys, side);
    return picked.length ? picked : [path];
  }

  /** `paths` are about to leave `file`'s list: the next arrow key goes on from there. */
  leaving(file: FileRef, paths: string[]) {
    this.#resume = fileAfter(this.#rows.order, file, paths, this.#rows.onePane);
  }
}
