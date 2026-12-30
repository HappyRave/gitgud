/** How far a following player may drift from the lead before it is put back, in seconds. */
export const DRIFT_S = 0.08;

export interface ClockPlayers {
  /** The players that play now, the lead (whose position is the clock's) first. */
  players: () => HTMLMediaElement[];
  /** The longest version, for seeking. */
  span: () => number;
  /** A player refused to play. */
  onfail?: (err: unknown) => void;
}

/**
 * The play position of an audio or video viewer: one lead player sets the time every frame,
 * the others follow it, and playing past the end starts again from the top.
 */
export class MediaClock {
  playing = $state(false);
  /** Seconds. */
  time = $state(0);
  #frame = 0;
  #opts: ClockPlayers;

  constructor(opts: ClockPlayers) {
    this.#opts = opts;
  }

  #onVisibility = () => {
    if (typeof document !== "undefined" && document.visibilityState === "hidden") {
      this.stop();
    }
  };

  start() {
    const list = this.#opts.players();
    if (list.length === 0) {
      return;
    }
    const maxDur = list.reduce((m, el) => (Number.isFinite(el.duration) && el.duration > m ? el.duration : m), 0);
    if (maxDur > 0 && this.time >= maxDur - 0.01) {
      this.time = 0;
    }
    const lead = list.find((el) => !(Number.isFinite(el.duration) && el.duration > 0 && this.time >= el.duration - 0.01)) ?? list[0];
    for (const el of list) {
      const targetTime = Number.isFinite(el.duration) && el.duration > 0 ? Math.min(this.time, el.duration) : this.time;
      el.currentTime = targetTime;
      if (Number.isFinite(el.duration) && el.duration > 0 && targetTime >= el.duration - 0.01) {
        el.pause();
        continue;
      }
      void el.play()?.catch?.((err: unknown) => {
        // Paused before it began: not a failure.
        if (el === lead && (err as Error | null)?.name !== "AbortError") {
          this.stop();
          this.#opts.onfail?.(err);
        }
      });
    }
    this.playing = true;
    if (typeof document !== "undefined") {
      document.removeEventListener("visibilitychange", this.#onVisibility);
      document.addEventListener("visibilitychange", this.#onVisibility);
    }
    cancelAnimationFrame(this.#frame);
    this.#frame = requestAnimationFrame(this.#tick);
  }

  stop() {
    this.playing = false;
    cancelAnimationFrame(this.#frame);
    if (typeof document !== "undefined") {
      document.removeEventListener("visibilitychange", this.#onVisibility);
    }
    for (const el of this.#opts.players()) {
      el.pause();
    }
  }

  toggle() {
    if (this.playing) {
      this.stop();
    } else {
      this.start();
    }
  }

  seek(t: number) {
    this.time = Math.min(this.#opts.span(), Math.max(0, t));
    for (const el of this.#opts.players()) {
      el.currentTime = Math.min(this.time, el.duration || this.time);
    }
  }

  #tick = () => {
    const list = this.#opts.players();
    const lead = list.find((el) => !el.ended);
    if (!this.playing) {
      return;
    }
    if (!lead) {
      // Ended since the last sample: at the end, so playing again starts from the top.
      this.time = Math.max(this.time, ...list.map((el) => (Number.isFinite(el.duration) ? el.duration : 0)));
      this.stop();
      return;
    }
    this.time = lead.currentTime;
    for (const el of list) {
      if (el === lead || el.ended) {
        continue;
      }
      if (Number.isFinite(el.duration) && el.duration > 0 && this.time >= el.duration - 0.01) {
        continue;
      }
      if (Math.abs(el.currentTime - this.time) > DRIFT_S) {
        el.currentTime = this.time;
      }
    }
    cancelAnimationFrame(this.#frame);
    this.#frame = requestAnimationFrame(this.#tick);
  };
}
