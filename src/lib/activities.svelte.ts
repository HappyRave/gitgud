import { untrack } from "svelte";

/** The reads and helpers under way, for a status strip: the last one started is told. */
export class Activities {
  label = $state<string | null>(null);
  #running: { label: string }[] = [];

  async run<T>(label: string, run: () => Promise<T>): Promise<T> {
    const activity = { label };
    this.#show([...this.#running, activity]);
    try {
      return await run();
    } finally {
      this.#show(this.#running.filter((a) => a !== activity));
    }
  }

  clear() {
    this.#show([]);
  }

  #show(running: { label: string }[]) {
    this.#running = running;
    untrack(() => {
      this.label = running.at(-1)?.label ?? null;
    });
  }
}
