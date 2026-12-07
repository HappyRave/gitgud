export type Point = [x: number, y: number];

export const clamp = (t: number, lo = 0, hi = 1) => Math.max(lo, Math.min(hi, t));
export const lerp = (a: number, b: number, t: number) => a + (b - a) * t;
export const ease = (t: number) => (t < 0.5 ? 2 * t * t : 1 - (-2 * t + 2) ** 2 / 2);

/** A fade over the part [from, to] of the transition. */
export const fade = (p: number, from: number, to: number) => clamp((p - from) / (to - from));

/** How far the hero has turned into the app view, eased, from the page's scroll. */
export const progress = (scrollY: number, length: number) => (length <= 0 ? 1 : ease(clamp(scrollY / length)));

export const lerpPoints = (from: Point[], to: Point[], t: number): Point[] =>
  from.map(([x, y], i) => [lerp(x, to[i][0], t), lerp(y, to[i][1], t)]);

/**
 * The section being read: the last one whose top has passed `line` (a y in page coordinates), or the
 * last one once the page is scrolled to the bottom.
 */
export function currentSection(tops: number[], line: number, atBottom: boolean): number {
  if (tops.length === 0) {
    return -1;
  }
  if (atBottom) {
    return tops.length - 1;
  }
  let cur = 0;
  tops.forEach((top, i) => {
    if (top <= line) {
      cur = i;
    }
  });
  return cur;
}

/**
 * The translate and scale that put the hero headline (`from`, its font size `fromSize`) on the
 * first commit's title (`to`, `toSize`), with the transform origin at the copy block's top-left.
 */
export function morph(copy: Point, from: Point, fromSize: number, to: Point, toSize: number) {
  const k = toSize / fromSize;
  return { k, tx: to[0] - copy[0] - (from[0] - copy[0]) * k, ty: to[1] - copy[1] - (from[1] - copy[1]) * k };
}
