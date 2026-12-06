export type FetchSide = "before" | "after";

/**
 * The "Fetch LFS object" buttons of a two-sided view: one fetch per side at a time, and why the
 * last one failed, per side.
 */
export class SideFetches {
  running = $state<Record<FetchSide, boolean>>({ before: false, after: false });
  error = $state<Record<FetchSide, string | null>>({ before: null, after: null });
  #gen = 0;

  async run(side: FetchSide, fetch: () => Promise<void>): Promise<void> {
    if (this.running[side]) {
      return;
    }
    const gen = this.#gen;
    this.running[side] = true;
    this.error[side] = null;
    try {
      await fetch();
    } catch (err) {
      if (gen === this.#gen) {
        this.error[side] = err instanceof Error ? err.message : String(err);
      }
    } finally {
      if (gen === this.#gen) {
        this.running[side] = false;
      }
    }
  }

  /** Another file or version: nothing under way is shown any more. */
  reset() {
    this.#gen += 1;
    this.running = { before: false, after: false };
    this.error = { before: null, after: null };
  }
}
