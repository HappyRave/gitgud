import { fitButtons } from "$lib/buttonFit";

/**
 * Device pixels per CSS pixel, kept current when the window moves to a screen with another scale.
 * Also sets what the CSS needs for that scale on the root: `--dpx`, one device pixel in CSS pixels,
 * which sizes are rounded to, and the shared button sizes' fits.
 */
class ScreenScale {
  value = $state(typeof devicePixelRatio === "number" ? devicePixelRatio : 1);

  constructor() {
    this.#publish();
    if (typeof matchMedia === "function") {
      this.#watch();
    }
  }

  #publish() {
    if (typeof document !== "undefined") {
      document.documentElement.style.setProperty("--dpx", `${1 / this.value}px`);
      fitButtons(this.value);
    }
  }

  // A resolution query matches one scale only, so each change re-arms it for the new one.
  #watch() {
    matchMedia(`(resolution: ${this.value}dppx)`).addEventListener(
      "change",
      () => {
        this.value = devicePixelRatio;
        this.#publish();
        this.#watch();
      },
      { once: true },
    );
  }
}

export const screenScale = new ScreenScale();
