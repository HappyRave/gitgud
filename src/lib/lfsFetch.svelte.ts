export type FetchSide = "before" | "after";

/**
 * The "Fetch LFS object" buttons of a two-sided view: one fetch per side at a time, and why the
 * last one failed, per side.
 */
export class SideFetches {
  running = $state<Record<FetchSide, boolean>>({ before: false, after: false });
  error = $state<Record<FetchSide, string | null>>({ before: null, after: null });

  async run(side: FetchSide, fetch: () => Promise<void>): Promise<void> {
    if (this.running[side]) {
      return;
    }
    this.running[side] = true;
    this.error[side] = null;
    try {
      await fetch();
    } catch (err) {
      this.error[side] = err instanceof Error ? err.message : String(err);
    } finally {
      this.running[side] = false;
    }
  }

  /** Another file or version: nothing under way is shown any more. */
  reset() {
    this.running = { before: false, after: false };
    this.error = { before: null, after: null };
  }
}
