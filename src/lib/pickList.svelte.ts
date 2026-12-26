/** The highlighted row of a list, while the box that filters it keeps the focus: the arrows go round, Enter picks. */
export class PickList<T> {
  readonly #rows: () => readonly T[];
  readonly #onpick: (row: T) => void;
  readonly #usable: (row: T) => boolean;
  #asked = $state(0);

  /** The highlighted row, -1 for none. */
  readonly at = $derived.by(() => {
    const rows = this.#rows();
    const at = Math.min(this.#asked, rows.length - 1);
    return at < 0 || this.#usable(rows[at]) ? at : rows.findIndex(this.#usable);
  });

  constructor(rows: () => readonly T[], onpick: (row: T) => void, usable: (row: T) => boolean = () => true) {
    this.#rows = rows;
    this.#onpick = onpick;
    this.#usable = usable;
  }

  /** Highlights row `at`, or the first one that can be picked if it can't; -1 highlights none. */
  go(at: number) {
    this.#asked = at;
  }

  #step(by: 1 | -1) {
    const rows = this.#rows();
    const from = this.at < 0 && by < 0 ? 0 : this.at;
    for (let i = 1; i <= rows.length; i++) {
      const at = (from + by * i + rows.length) % rows.length;
      if (this.#usable(rows[at])) {
        this.#asked = at;
        return;
      }
    }
  }

  /** Takes the arrows and Enter; tells whether it did. */
  onkeydown(event: KeyboardEvent): boolean {
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      this.#step(event.key === "ArrowDown" ? 1 : -1);
    } else if (event.key === "Enter" && this.at >= 0) {
      this.#onpick(this.#rows()[this.at]);
    } else {
      return false;
    }
    event.preventDefault();
    return true;
  }

  /** Attached to the list: keeps the highlighted option in view. */
  readonly follow = (list: HTMLElement) => {
    list.querySelectorAll<HTMLElement>("[role='option']")[this.at]?.scrollIntoView?.({ block: "nearest" });
  };
}
