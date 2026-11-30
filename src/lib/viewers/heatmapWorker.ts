import type { Channel, HeatmapStats } from "./heatmap";

export interface Heatmap extends HeatmapStats {
  bitmap: ImageBitmap;
}

type Answer = { id: number; error?: string; stale?: true } & Partial<Heatmap>;

/**
 * The image diff's heatmap, read and painted in a worker: an 8K pair is half a gigabyte of
 * pixels, which the window must not hold up for. Only the newest paint asked for answers.
 */
export class HeatmapWorker {
  #worker = new Worker(new URL("./heatmap.worker.ts", import.meta.url), { type: "module" });
  #pair = 0;
  #id = 0;
  #sent: Promise<void> = Promise.resolve();
  #waiting = new Map<number, { resolve: (h: Heatmap | null) => void; reject: (e: Error) => void }>();

  constructor() {
    this.#worker.onmessage = (e: MessageEvent<Answer>) => {
      const m = e.data;
      const job = this.#waiting.get(m.id);
      this.#waiting.delete(m.id);
      if (!job) {
        m.bitmap?.close();
      } else if (m.error !== undefined) {
        job.reject(new Error(m.error));
      } else if (m.stale) {
        job.resolve(null);
      } else {
        job.resolve({ bitmap: m.bitmap!, changed: m.changed!, maxDelta: m.maxDelta! });
      }
    };
    this.#worker.onerror = (e) => {
      for (const job of this.#waiting.values()) {
        job.reject(new Error(e.message || "the pixel diff stopped"));
      }
      this.#waiting.clear();
    };
  }

  /** Hands the worker a new pair to read; the paints that follow use it. */
  setPair(before: HTMLImageElement, after: HTMLImageElement, w: number, h: number) {
    const pair = ++this.#pair;
    const previous = this.#sent;
    // After the previous pair's post, so the worker gets pairs in order; its failure is its own.
    this.#sent = Promise.all([createImageBitmap(before), createImageBitmap(after), previous.catch(() => {})]).then(([b, a]) =>
      this.#worker.postMessage({ pair, before: b, after: a, w, h }, [b, a]),
    );
  }

  /** The heatmap of the current pair, or null when a newer paint was asked for meanwhile. */
  async paint(channel: Channel, gain: number): Promise<Heatmap | null> {
    const id = ++this.#id;
    for (const job of this.#waiting.values()) {
      job.resolve(null);
    }
    this.#waiting.clear();
    const pair = this.#pair;
    await this.#sent;
    if (id !== this.#id) {
      return null;
    }
    return new Promise((resolve, reject) => {
      this.#waiting.set(id, { resolve, reject });
      this.#worker.postMessage({ id, pair, channel, gain });
    });
  }

  /** Ends the worker and frees the pixels it holds. */
  stop() {
    this.#worker.terminate();
    for (const job of this.#waiting.values()) {
      job.resolve(null);
    }
    this.#waiting.clear();
  }
}
