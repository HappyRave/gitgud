import { clearRepoCaches, repoCaches, type RepoCache } from "$lib/api";
import { modelCache } from "$lib/model/cache";
import { untrack } from "svelte";

export const diskOf = (c: RepoCache) => c.previewBytes + c.unityBytes;
const sumDisk = (caches: RepoCache[]) => caches.reduce((n, c) => n + diskOf(c), 0);

type Track = <T>(label: string, run: () => Promise<T>) => Promise<T>;

/** gitgud's own caches in the shown repos. Construct it while a component initializes. */
export class Caches {
  list = $state.raw<RepoCache[] | null>(null);
  /** What the 3D viewers keep loaded. */
  memory = $state(0);
  error = $state<string | null>(null);
  /** The root being cleared, or "all". */
  clearing = $state<string | null>(null);
  freed = $state<number | null>(null);

  disk = $derived(sumDisk(this.list ?? []));
  total = $derived(this.disk + this.memory);
  /** Biggest first. */
  ranked = $derived([...(this.list ?? [])].sort((a, b) => diskOf(b) - diskOf(a)));

  #roots: () => string[];
  #track: Track;
  #seq = 0;

  constructor(roots: () => string[], track: Track) {
    this.#roots = roots;
    this.#track = track;
    // Callers pass a fresh array on every render: only a real change of repos reads again.
    const key = $derived(roots().join("\n"));
    $effect(() => {
      void key;
      untrack(() => void this.load());
      return () => {
        this.#seq++;
      };
    });
  }

  async load() {
    const mine = ++this.#seq;
    try {
      const list = await repoCaches(this.#roots());
      if (mine === this.#seq) {
        this.list = list;
        this.memory = modelCache.stats().bytes;
        this.error = null;
      }
    } catch (e) {
      if (mine === this.#seq) {
        this.error = String(e);
      }
    }
  }

  /** Clears one repo's caches on disk. */
  clear(root: string) {
    return this.#clear([root], false, root);
  }

  /** Clears every shown repo's caches, and what the 3D viewers keep loaded. */
  clearAll() {
    return this.#clear(this.#roots(), true, "all");
  }

  async #clear(roots: string[], withMemory: boolean, key: string) {
    if (this.clearing !== null) {
      return;
    }
    const freed = sumDisk((this.list ?? []).filter((c) => roots.includes(c.root))) + (withMemory ? this.memory : 0);
    this.clearing = key;
    this.freed = null;
    let failed: string | null = null;
    try {
      await this.#track("Clearing caches…", async () => {
        for (const root of roots) {
          await clearRepoCaches(root);
        }
      });
      if (withMemory) {
        modelCache.clear();
      }
      this.freed = freed;
    } catch (e) {
      failed = String(e);
    }
    await this.load();
    this.error = failed ?? this.error;
    this.clearing = null;
  }
}
