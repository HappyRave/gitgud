import { clock } from "$lib/time";
import type { Choice } from "./property";

export type Picks = ReadonlyMap<string, Choice>;

/** The merged file's 3D result, built on demand from the picks of that moment. */
export class ResultDraft {
  built = $state.raw<{ picks: Picks; at: string; bust: number } | null>(null);
  building = $state(false);
  error = $state<string | null>(null);
  /** A newer build, another file or a changed conflict moves this on, and older builds are dropped. */
  #seq = 0;
  readonly #write: (picks: Picks) => Promise<unknown>;

  /** `write` drafts the merged file for these picks. */
  constructor(write: (picks: Picks) => Promise<unknown>) {
    this.#write = write;
  }

  reset() {
    this.#seq += 1;
    this.built = null;
    this.building = false;
    this.error = null;
  }

  async build(current: Picks) {
    const picks = new Map(current);
    const seq = ++this.#seq;
    this.building = true;
    this.error = null;
    try {
      await this.#write(picks);
      if (seq === this.#seq) {
        this.built = { picks, at: clock(Date.now() / 1000), bust: (this.built?.bust ?? 0) + 1 };
      }
    } catch (err) {
      if (seq === this.#seq) {
        this.error = String(err);
      }
    }
    if (seq === this.#seq) {
      this.building = false;
    }
  }
}
