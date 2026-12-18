/** Every resize fold runs this long, on the tab fold's easing (R15, Max 2026-12-03). */
export const FOLD_MS = 260;
/** A fold comes back only once the window has this much room to spare, so a size resting on a threshold can't flicker. */
export const FOLD_SLACK = 24;

/** CSS `cubic-bezier(x1, y1, x2, y2)` as a function of progress. */
export function cubicBezier(x1: number, y1: number, x2: number, y2: number): (t: number) => number {
  const at = (a: number, b: number, s: number) => 3 * a * s * (1 - s) ** 2 + 3 * b * s * s * (1 - s) + s ** 3;
  const slope = (a: number, b: number, s: number) => 3 * a * (1 - s) ** 2 + 6 * (b - a) * s * (1 - s) + 3 * (1 - b) * s * s;
  return (t) => {
    if (t <= 0 || t >= 1) {
      return Math.min(1, Math.max(0, t));
    }
    let s = t;
    for (let i = 0; i < 8; i++) {
      const d = slope(x1, x2, s);
      if (Math.abs(d) < 1e-6) {
        break;
      }
      s -= (at(x1, x2, s) - t) / d;
    }
    return at(y1, y2, Math.min(1, Math.max(0, s)));
  };
}

export const foldEase = cubicBezier(0.2, 0.7, 0.2, 1);

export function reducedMotion(): boolean {
  return typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches;
}
