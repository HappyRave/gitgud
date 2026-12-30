/** `rows` cut into blocks of at most `size`, drawn (or left as a spacer) together. */
export function blocks<T>(rows: readonly T[], size: number): T[][] {
  const out: T[][] = [];
  for (let i = 0; i < rows.length; i += size) {
    out.push(rows.slice(i, i + size));
  }
  return out;
}

/**
 * Which blocks of a long list are drawn: the first two at once, the others once their spacer
 * comes within a screen or so of the scrolled view, then kept. A list of tens of thousands of
 * rows costs what the user has scrolled past, not its length.
 */
export class DrawnBlocks {
  drawn = $state.raw<ReadonlySet<number>>(new Set([0, 1]));
  #observer: IntersectionObserver | null = null;
  #spacers = new Map<Element, number>();

  /** Back to the first two blocks, for a new list. */
  reset() {
    this.drawn = new Set([0, 1]);
  }

  /** Forgets the blocks past the end of a list that is now `count` blocks long. */
  trim(count: number) {
    const kept = [...this.drawn].filter((b) => b < Math.max(count, 2));
    if (kept.length < this.drawn.size) {
      this.drawn = new Set(kept);
    }
  }

  draw(block: number) {
    if (block >= 0 && !this.drawn.has(block)) {
      this.drawn = new Set([...this.drawn, block]);
    }
  }

  /** Starts drawing spacers that near the view of `scroller`; returns the stop. */
  watch(scroller: HTMLElement | null): () => void {
    this.#observer = new IntersectionObserver(
      (entries) => {
        const added: number[] = [];
        for (const entry of entries) {
          const block = this.#spacers.get(entry.target);
          if (entry.isIntersecting && block !== undefined && block >= 0 && !this.drawn.has(block)) {
            added.push(block);
          }
        }
        if (added.length > 0) {
          this.drawn = new Set([...this.drawn, ...added]);
        }
      },
      { root: scroller, rootMargin: "800px 0px" },
    );
    for (const el of this.#spacers.keys()) {
      this.#observer.observe(el);
    }
    return () => {
      this.#observer?.disconnect();
      this.#observer = null;
    };
  }

  /** Action for the spacer standing in for block `block`. */
  spacer = (el: Element, block: number) => {
    this.#spacers.set(el, block);
    this.#observer?.observe(el);
    return {
      destroy: () => {
        this.#spacers.delete(el);
        this.#observer?.unobserve(el);
      },
    };
  };
}
