/**
 * A button's job: one run at a time, `running` while it goes, its failure handed to `onerror`
 * (which first gets `null`, clearing the last one).
 */
export class Action {
  running = $state(false);
  #onerror: (message: string | null) => void;

  constructor(onerror: (message: string | null) => void) {
    this.#onerror = onerror;
  }

  async run(job: () => Promise<unknown>): Promise<void> {
    if (this.running) {
      return;
    }
    this.running = true;
    this.#onerror(null);
    try {
      await job();
    } catch (err) {
      this.#onerror(String(err));
    } finally {
      this.running = false;
    }
  }
}
