import { SvelteSet } from "svelte/reactivity";
import type { LibraryRepo, OpenTabState, RepoSummary } from "$lib/api";
import { repoName } from "$lib/text";
import { pathKey, samePath } from "./filter";

export interface RepoTabInfo {
  path: string;
  name: string;
  dirtyCount: number;
  locksHeld: number;
}

/** The open repository tabs, and the one shown. */
export class OpenTabs {
  list = $state<RepoTabInfo[]>([]);
  /** `null` when the Library is shown. */
  activePath = $state<string | null>(null);
  readonly keys = $derived(new Set(this.list.map((t) => pathKey(t.path))));
  /** Tabs whose repo is open or opening: their views stay mounted while hidden. */
  readonly mounted = new SvelteSet<string>();
  /** Restored tabs still to open behind the shown one. */
  #waiting: string[] = [];
  /** The restored tab opening now; the next one waits for it. */
  #opening: string | null = null;
  /** Shown before the last one opened; a repo that can't open goes back to it. */
  #previous: string | null = null;
  readonly #repos: () => LibraryRepo[];
  readonly #save: () => void;

  /** `repos` names a new tab; `save` runs after every change the user makes. */
  constructor(repos: () => LibraryRepo[], save: () => void) {
    this.#repos = repos;
    this.#save = save;
  }

  isActive(path: string): boolean {
    return this.activePath !== null && samePath(this.activePath, path);
  }

  has(path: string): boolean {
    return this.keys.has(pathKey(path));
  }

  open(path: string) {
    const existing = this.list.find((t) => samePath(t.path, path));
    if (existing) {
      this.activePath = existing.path;
    } else {
      this.#previous = this.activePath;
      this.list = [...this.list, this.#info(path)];
      this.activePath = path;
    }
    this.#save();
  }

  select(path: string | null) {
    if (path !== null) {
      this.#previous = this.activePath;
    }
    this.activePath = path;
    this.#save();
  }

  /** Shows the next tab (`1`) or the one before (`-1`), the Library being the first. */
  cycle(step: number) {
    const order = [null, ...this.list.map((t) => t.path)];
    const at = this.list.findIndex((t) => this.isActive(t.path)) + 1;
    this.select(order[(at + step + order.length) % order.length]);
  }

  /** Closes a tab; its neighbour takes its place. */
  close(path: string) {
    const at = this.list.findIndex((t) => samePath(t.path, path));
    if (at < 0) {
      return;
    }
    const active = this.isActive(path);
    this.#remove(path);
    if (active) {
      this.activePath = this.list[Math.min(at, this.list.length - 1)]?.path ?? null;
    }
    this.#save();
  }

  /** Closes a tab whose repo can't open, back to the one shown before. */
  drop(path: string) {
    const active = this.isActive(path);
    this.#remove(path);
    if (active) {
      this.activePath = this.#previous !== null && this.has(this.#previous) ? this.#previous : null;
    }
    this.#save();
  }

  restore(saved: OpenTabState) {
    this.list = saved.openPaths.map((path) => this.#info(path));
    this.activePath = saved.activePath !== null && this.has(saved.activePath) ? saved.activePath : (this.list[0]?.path ?? null);
    this.#opening = this.activePath;
    this.#waiting = saved.openPaths.filter((path) => !this.isActive(path));
  }

  /** The repo of a tab is open and read: after a restored one, the next opens behind the shown tab. */
  settled(path: string) {
    if (this.#opening === null || !samePath(this.#opening, path)) {
      return;
    }
    this.#opening = this.#waiting.find((p) => this.has(p) && !this.mounted.has(pathKey(p))) ?? null;
    if (this.#opening !== null) {
      this.#waiting = this.#waiting.slice(this.#waiting.indexOf(this.#opening) + 1);
      this.mounted.add(pathKey(this.#opening));
    }
  }

  /** The repo of a hidden tab can't open: showing the tab tries again. */
  unload(path: string) {
    this.mounted.delete(pathKey(path));
    this.settled(path);
  }

  setDirty(path: string, dirtyCount: number) {
    // A new array makes the title bar measure its tabs again.
    if (this.list.some((t) => samePath(t.path, path) && t.dirtyCount !== dirtyCount)) {
      this.list = this.list.map((t) => (samePath(t.path, path) ? { ...t, dirtyCount } : t));
    }
  }

  applySummaries(byKey: ReadonlyMap<string, RepoSummary>) {
    this.list = this.list.map((t) => {
      const s = byKey.get(pathKey(t.path));
      return s ? { ...t, dirtyCount: s.dirtyCount, locksHeld: s.locksHeld } : t;
    });
  }

  #remove(path: string) {
    this.mounted.delete(pathKey(path));
    this.list = this.list.filter((t) => !samePath(t.path, path));
    this.settled(path);
  }

  #info(path: string): RepoTabInfo {
    const repo = this.#repos().find((r) => samePath(r.path, path));
    return {
      path,
      name: repo?.name ?? repoName(path),
      dirtyCount: repo?.cached?.dirtyCount ?? 0,
      locksHeld: repo?.cached?.locksHeld ?? 0,
    };
  }
}
