import { repoComposition, type Composition } from "$lib/api";
import { whileFreshAfter } from "$lib/whileFresh";
import { DiskReadings } from "./disk.svelte";

/** The read waits this long after the tab or HEAD last changed, so opening a repo stays fast. */
export const SETTLE_MS = 1000;

/**
 * What the repo in front is made of at HEAD. A new HEAD leaves the old answer up until its own is
 * in; another repo doesn't. Construct it while a component initializes.
 */
export class RepoComposition {
  readonly disk = new DiskReadings();
  #repoId: () => number | null;
  #answer = $state.raw<{ repoId: number; value: Composition | null; error: string | null } | null>(null);
  #tries = $state(0);

  constructor(repoId: () => number | null, head: () => string | null) {
    this.#repoId = repoId;
    $effect(() => {
      const id = repoId();
      void head();
      void this.#tries;
      if (id === null) {
        return;
      }
      return whileFreshAfter(
        SETTLE_MS,
        () => repoComposition(id),
        (value) => (this.#answer = { repoId: id, value, error: null }),
        (err) => (this.#answer = { repoId: id, value: this.value, error: String(err) }),
      );
    });
  }

  get value(): Composition | null {
    return this.#current?.value ?? null;
  }

  get error(): string | null {
    return this.#current?.error ?? null;
  }

  retry() {
    this.#tries += 1;
  }

  get #current() {
    return this.#answer?.repoId === this.#repoId() ? this.#answer : null;
  }
}
