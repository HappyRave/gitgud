import type { BinarySide } from "$lib/api";

export type FetchSide = "before" | "after";

/** Downloads a side's LFS object; `meta` is null when the view couldn't tell which one it is. */
export type FetchLfs = (side: FetchSide, meta: BinarySide | null) => Promise<void>;

/**
 * The "Fetch LFS object" buttons of a two-sided view: one fetch per side at a time, and why the
 * last one failed, per side.
 */
export class SideFetches<S extends string = FetchSide> {
  readonly #sides: readonly [S, S];
  running = $state<Record<S, boolean>>({} as Record<S, boolean>);
  error = $state<Record<S, string | null>>({} as Record<S, string | null>);
  #gen = 0;

  constructor(first: S = "before" as S, second: S = "after" as S) {
    this.#sides = [first, second];
    this.running = this.#blank(false);
    this.error = this.#blank(null);
  }

  #blank<V>(val: V): Record<S, V> {
    return { [this.#sides[0]]: val, [this.#sides[1]]: val } as Record<S, V>;
  }

  async run(side: S, fetch: () => Promise<void>): Promise<void> {
    if (this.running[side]) {
      return;
    }
    const gen = this.#gen;
    this.running = { ...this.running, [side]: true };
    this.error = { ...this.error, [side]: null };
    try {
      await fetch();
    } catch (err) {
      if (gen === this.#gen) {
        this.error = { ...this.error, [side]: err instanceof Error ? err.message : String(err) };
      }
    } finally {
      if (gen === this.#gen) {
        this.running = { ...this.running, [side]: false };
      }
    }
  }

  /** Another file or version: nothing under way is shown any more. */
  reset() {
    this.#gen += 1;
    this.running = this.#blank(false);
    this.error = this.#blank(null);
  }
}
