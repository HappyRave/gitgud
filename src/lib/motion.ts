import type { TransitionConfig } from "svelte/transition";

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
/** `foldEase` played backwards in time, for a closing that mirrors an opening (CSS: `cubic-bezier(.8, 0, .8, .3)`). */
export const foldBack = (t: number) => 1 - foldEase(1 - t);

export function reducedMotion(): boolean {
  return typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches;
}

/** Whether something folded below `at` stays folded at `size`: it folds below `at` and unfolds only from `at + slack`. */
export function held(folded: boolean, size: number, at: number, slack = FOLD_SLACK): boolean {
  return size < at || (folded && size < at + slack);
}

/** One threshold with memory, for a `$derived`: `hold.at(width)` is true while folded. */
export class Hold {
  #folded = false;
  constructor(readonly below: number) {}
  at(size: number): boolean {
    return (this.#folded = held(this.#folded, size, this.below));
  }
}

const px = (s: CSSStyleDeclaration, p: string) => parseFloat(s.getPropertyValue(p)) || 0;

/**
 * Svelte transition for a piece of a row that folds away: its width, padding, border and margins
 * close to 0 (the parent's flex gap too), and it fades out over the last part of the closing.
 */
export function foldX(node: HTMLElement, { duration = FOLD_MS, easing = foldEase }: { duration?: number; easing?: (t: number) => number } = {}): TransitionConfig {
  if (reducedMotion()) {
    return { duration: 0 };
  }
  const s = getComputedStyle(node);
  const parent = node.parentElement ? getComputedStyle(node.parentElement) : null;
  const gap = parent && parent.display.includes("flex") ? px(parent, "column-gap") : 0;
  const w = node.getBoundingClientRect().width;
  const [pl, pr, bl, br, ml, mr] = ["padding-left", "padding-right", "border-left-width", "border-right-width", "margin-left", "margin-right"].map((p) => px(s, p));
  return {
    duration,
    easing,
    css: (t) =>
      `overflow:hidden;white-space:nowrap;flex-grow:0;flex-shrink:0;min-width:0;max-width:none;box-sizing:border-box;` +
      `width:${t * w}px;padding-left:${t * pl}px;padding-right:${t * pr}px;` +
      `border-left-width:${t * bl}px;border-right-width:${t * br}px;` +
      `margin-left:${t * ml}px;margin-right:${t * mr - (1 - t) * gap}px;opacity:${Math.min(1, t / 0.6)}`,
  };
}
