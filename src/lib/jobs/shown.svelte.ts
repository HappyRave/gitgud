import { untrack } from "svelte";

/** A job shorter than this never shows in the strip. */
export const SHOW_AFTER_MS = 120;
/** Back-to-back jobs (a stage, then a refresh's write) keep the indicator up in between. */
export const HIDE_AFTER_MS = 400;

/**
 * `source()` as the strip shows it: a value appears once it has lasted `SHOW_AFTER_MS`, follows
 * the source while shown, and goes once the source has been empty for `HIDE_AFTER_MS`.
 * Construct it while a component initializes.
 */
export class Shown<T> {
  value = $state.raw<T | null>(null);
  #latest: T | null = null;
  #timer: ReturnType<typeof setTimeout> | null = null;

  constructor(source: () => T | null) {
    $effect(() => {
      const next = source();
      this.#latest = next;
      const shown = untrack(() => this.value) !== null;
      if (next !== null && shown) {
        this.#clear();
        this.value = next;
      } else if (next !== null) {
        this.#later(SHOW_AFTER_MS);
      } else if (shown) {
        this.#later(HIDE_AFTER_MS);
      } else {
        this.#clear();
      }
    });
    $effect(() => () => this.#clear());
  }

  #later(ms: number) {
    if (this.#timer !== null) {
      return;
    }
    this.#timer = setTimeout(() => {
      this.#timer = null;
      this.value = this.#latest;
    }, ms);
  }

  #clear() {
    if (this.#timer !== null) {
      clearTimeout(this.#timer);
      this.#timer = null;
    }
  }
}
