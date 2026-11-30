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

  start() {
    const list = this.#opts.players();
    const lead = list[0];
    if (!lead) {
      return;
    }
    if (Number.isFinite(lead.duration) && this.time >= lead.duration - 0.01) {
      this.time = 0;
    }
    for (const el of list) {
      el.currentTime = this.time;
      void el.play()?.catch?.((err: unknown) => {
        if (el === lead && this.#opts.onfail) {
          this.playing = false;
          this.#opts.onfail(err);
        }
      });
    }
    this.playing = true;
    this.#frame = requestAnimationFrame(this.#tick);
  }

  stop() {
    this.playing = false;
    cancelAnimationFrame(this.#frame);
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
    const [lead, ...followers] = this.#opts.players();
    if (!lead || !this.playing) {
      return;
    }
    this.time = lead.currentTime;
    for (const el of followers) {
      if (Math.abs(el.currentTime - Math.min(this.time, el.duration || this.time)) > DRIFT_S) {
        el.currentTime = this.time;
      }
    }
    if (lead.ended) {
      this.stop();
      return;
    }
    this.#frame = requestAnimationFrame(this.#tick);
  };
}
