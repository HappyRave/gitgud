/** Device pixels per CSS pixel, kept current when the window moves to a screen with another scale. */
class ScreenScale {
  value = $state(typeof devicePixelRatio === "number" ? devicePixelRatio : 1);

  constructor() {
    if (typeof matchMedia === "function") {
      this.#watch();
    }
  }

  // A resolution query matches one scale only, so each change re-arms it for the new one.
  #watch() {
    matchMedia(`(resolution: ${this.value}dppx)`).addEventListener(
      "change",
      () => {
        this.value = devicePixelRatio;
        this.#watch();
      },
      { once: true },
    );
  }
}

export const screenScale = new ScreenScale();
