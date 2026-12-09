export interface OpenTicket {
  /** The tab became visible: open it now if it is still waiting. */
  promote(): void;
  /** The tab closed: drop it if it is still waiting. */
  cancel(): void;
}

interface Entry {
  run: () => Promise<void>;
  started: boolean;
}

/**
 * Repo tabs open without competing with the one on screen: a visible tab opens at once, hidden
 * ones wait until no visible open is under way, then open one at a time.
 */
export class OpenQueue {
  #visible = 0;
  #background = false;
  #waiting: Entry[] = [];

  open(visible: boolean, run: () => Promise<void>): OpenTicket {
    const entry: Entry = { run, started: false };
    if (visible) {
      this.#startVisible(entry);
    } else {
      this.#waiting.push(entry);
      // Tabs mount in order: give a visible tab mounted later in the same flush its head start.
      queueMicrotask(() => this.#pump());
    }
    return {
      promote: () => {
        if (!entry.started) {
          this.#remove(entry);
          this.#startVisible(entry);
        }
      },
      cancel: () => this.#remove(entry),
    };
  }

  #startVisible(entry: Entry) {
    entry.started = true;
    this.#visible++;
    void entry.run().finally(() => {
      this.#visible--;
      this.#pump();
    });
  }

  #pump() {
    if (this.#visible > 0 || this.#background) {
      return;
    }
    const entry = this.#waiting.shift();
    if (!entry) {
      return;
    }
    entry.started = true;
    this.#background = true;
    void entry.run().finally(() => {
      this.#background = false;
      this.#pump();
    });
  }

  #remove(entry: Entry) {
    this.#waiting = this.#waiting.filter((e) => e !== entry);
  }
}

/** The app's queue, shared by every repo tab. */
export const openQueue = new OpenQueue();
