import { appStats, type AppStats } from "$lib/api";

export const INTERVAL_MS = 2000;
/** 20 samples at 2 s: the trace covers the last 40 seconds. */
export const HISTORY = 20;

/** Polls `app_stats` while anything shows it and the window is visible; keeps the CPU history. */
class StatsFeed {
  latest = $state<AppStats | null>(null);
  history = $state<number[]>([]);
  error = $state<string | null>(null);
  private users = 0;
  private timer: ReturnType<typeof setInterval> | null = null;
  private inFlight = false;

  /** Starts polling for one viewer; returns the function that stops it. */
  subscribe(): () => void {
    this.users += 1;
    if (this.timer === null) {
      void this.tick();
      this.timer = setInterval(() => void this.tick(), INTERVAL_MS);
    }
    return () => {
      this.users -= 1;
      if (this.users === 0 && this.timer !== null) {
        clearInterval(this.timer);
        this.timer = null;
      }
    };
  }

  async tick() {
    if (document.visibilityState === "hidden" || this.inFlight) {
      return;
    }
    this.inFlight = true;
    try {
      const s = await appStats();
      this.latest = s;
      this.history = [...this.history.slice(-(HISTORY - 1)), s.cpu];
      this.error = null;
    } catch (e) {
      this.latest = null;
      this.history = [];
      this.error = String(e);
    } finally {
      this.inFlight = false;
    }
  }
}

export const statsFeed = new StatsFeed();


/** The colour step of a CPU share: amber above 50%, orange above 85%. */
export function cpuLevel(cpu: number): "" | "hot" | "burn" {
  return cpu > 85 ? "burn" : cpu > 50 ? "hot" : "";
}

/** Polyline points for `history` (0–100) right-aligned in a `w`×`h` box, newest at the right. */
export function tracePoints(history: number[], w: number, h: number): string {
  const step = w / (HISTORY - 1);
  const start = w - (history.length - 1) * step;
  return history
    .map((v, i) => `${(start + i * step).toFixed(1)},${(h - 1 - (Math.min(100, Math.max(0, v)) / 100) * (h - 2)).toFixed(1)}`)
    .join(" ");
}
