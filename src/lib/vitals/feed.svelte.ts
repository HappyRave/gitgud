import { vitals, type RepoTraffic, type VitalsSample } from "$lib/api";
import { untrack } from "svelte";

export const INTERVAL_MS = 2000;
export const KEEP_MS = 60 * 60_000;

/**
 * gitgud's last hour of CPU, memory and network, and what each repo moved. The backend samples on
 * its own; this asks for what is new while anything shows it and the window is visible.
 */
export class VitalsFeed {
  samples = $state.raw<VitalsSample[]>([]);
  traffic = $state.raw<RepoTraffic[]>([]);
  error = $state<string | null>(null);
  latest = $derived(this.samples.at(-1) ?? null);
  #users = 0;
  #timer: ReturnType<typeof setInterval> | null = null;
  #inFlight = false;

  /** Starts asking for one viewer; returns the function that stops it. */
  subscribe(): () => void {
    this.#users += 1;
    if (this.#timer === null) {
      untrack(() => this.#ask());
      this.#timer = setInterval(this.#ask, INTERVAL_MS);
      document.addEventListener("visibilitychange", this.#ask);
    }
    let active = true;
    return () => {
      if (!active) {
        return;
      }
      active = false;
      this.#users -= 1;
      if (this.#users === 0 && this.#timer !== null) {
        clearInterval(this.#timer);
        this.#timer = null;
        document.removeEventListener("visibilitychange", this.#ask);
      }
    };
  }

  #ask = () => void this.tick();

  async tick() {
    if (document.visibilityState === "hidden" || this.#inFlight) {
      return;
    }
    this.#inFlight = true;
    try {
      const last = this.samples.at(-1)?.at ?? 0;
      const news = await vitals(last);
      const fresh = news.samples.filter((s) => s.at > last);
      if (fresh.length) {
        const oldest = fresh[fresh.length - 1].at - KEEP_MS;
        this.samples = [...this.samples, ...fresh].filter((s) => s.at >= oldest);
      }
      this.traffic = news.traffic;
      this.error = null;
    } catch (e) {
      this.error = String(e);
    } finally {
      this.#inFlight = false;
    }
  }

  forget() {
    this.samples = [];
    this.traffic = [];
    this.error = null;
  }
}

export const vitalsFeed = new VitalsFeed();
