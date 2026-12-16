import { notify, type NewsOf, type Overlap, type OverlapFile } from "$lib/api";
import { prefs } from "$lib/prefs.svelte";
import { repoName } from "$lib/text";
import { advice, headline, headsUpKey } from "./radar";

/**
 * A repo tab's overlap radar (R11-B): the backend's last reading, and the won't-merge heads-ups
 * it told that aren't dismissed.
 */
export class OverlapWatch {
  radar = $state.raw<Overlap | null>(null);
  headsUp = $state.raw<OverlapFile[]>([]);

  take({ overlap, fresh }: NewsOf<"overlap">, root: string) {
    this.radar = overlap;
    const there = new Set(overlap?.files.map(headsUpKey));
    this.headsUp = [...fresh, ...this.headsUp.filter((f) => there.has(headsUpKey(f)))];
    if (fresh.length && prefs.overlapNotify && !document.hasFocus()) {
      notify(`gitgud · ${repoName(root)}: ${headline(fresh[0])}`, advice(fresh[0])).catch((err) =>
        console.error("overlap notification:", err),
      );
    }
  }

  dismiss() {
    this.headsUp = [];
  }
}
