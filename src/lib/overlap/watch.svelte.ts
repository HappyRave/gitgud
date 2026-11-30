import { notify, overlap as readOverlap, type Overlap, type OverlapFile } from "$lib/api";
import { prefs } from "$lib/prefs.svelte";
import { repoName } from "$lib/text";
import { advice, freshHeadsUps, headline, headsUpKey } from "./radar";

/** How long status reads must settle before the radar reads again, so a save storm costs one read. */
export const RADAR_DELAY_MS = 1500;

/**
 * A repo tab's overlap radar (R11-B): the last read, and the won't-merge heads-ups announced and
 * not dismissed, each `path@commit` told once.
 */
export class OverlapWatch {
  radar = $state.raw<Overlap | null>(null);
  headsUp = $state.raw<OverlapFile[]>([]);
  #told = new Set<string>();
  #repo: number | null = null;

  /** Reads the radar for repo `id` (at `root`) after the settle delay; returns the cancel. */
  schedule(id: number, root: () => string | null): () => void {
    if (this.#repo !== id) {
      this.#repo = id;
      this.#told = new Set();
      this.headsUp = [];
      this.radar = null;
    }
    let stale = false;
    const timer = setTimeout(() => {
      readOverlap(id).then(
        (next) => {
          const at = root();
          if (!stale && at !== null) {
            this.#take(next, at);
          }
        },
        (err) => console.error("overlap radar:", err),
      );
    }, RADAR_DELAY_MS);
    return () => {
      stale = true;
      clearTimeout(timer);
    };
  }

  dismiss() {
    this.headsUp = [];
  }

  #take(next: Overlap | null, root: string) {
    this.radar = next;
    const still = (f: OverlapFile) => next?.files.some((n) => headsUpKey(n) === headsUpKey(f)) ?? false;
    const fresh = freshHeadsUps(next, this.#told);
    for (const f of fresh) {
      this.#told.add(headsUpKey(f));
    }
    this.headsUp = [...fresh, ...this.headsUp.filter(still)];
    if (fresh.length && prefs.overlapNotify && !document.hasFocus()) {
      notify(`gitgud · ${repoName(root)}: ${headline(fresh[0])}`, advice(fresh[0])).catch((err) =>
        console.error("overlap notification:", err),
      );
    }
  }
}
