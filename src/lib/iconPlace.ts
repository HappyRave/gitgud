import { fitIcon, strokeFor, type FittedIcon } from "$lib/iconFit";
import { inkRows, type Ink } from "$lib/iconRaster";
import type { IconDef } from "$lib/icons";

/** A fitted icon with its ink, ready to centre on text whose capitals are a given height. */
export interface PlacedIcon {
  icon: FittedIcon;
  ink: Ink;
  /** How far, in device pixels, its ink centre misses the capitals' centre at the best whole-pixel placement. */
  miss: number;
}

/** A miss up to this reads as centred: a quarter pixel is below what antialiasing lets the eye place. */
export const CENTRED = 0.25;

const cache = new Map<string, PlacedIcon>();

/** Distance from `v` to the nearest whole number. */
const offGrid = (v: number) => Math.abs(v - Math.round(v));

/**
 * Fits `def` at `scale` (device pixels per icon unit) to sit centred on capitals `capRows` device pixels
 * tall. Candidates in order of preference: the plain fit, then stretches of one and two device pixels
 * either way. The first whose ink centre lands within `CENTRED` of the capitals' centre wins, else the
 * closest (a lone horizontal line of the wrong parity stays half a pixel off: Max, 2026-12-10).
 */
export function fitForText(name: string, def: IconDef, scale: number, capRows: number): PlacedIcon {
  const parity = (capRows % 2) as 0 | 1;
  const key = `${name}|${scale}|${parity}`;
  const hit = cache.get(key);
  if (hit) {
    return hit;
  }
  let best: PlacedIcon | null = null;
  for (const grow of [0, 1, -1, 2, -2]) {
    const icon = fitIcon(def, { scale, stroke: strokeFor(scale), parity, grow });
    const ink = inkRows(icon);
    const miss = offGrid((ink.top + ink.bottom) / 2 - capRows / 2);
    if (!best || miss < best.miss - 1e-9) {
      best = { icon, ink, miss };
    }
    if (miss <= CENTRED) {
      break;
    }
  }
  cache.set(key, best!);
  return best!;
}

/** Whole device pixels from a placed icon's top down to the baseline, so its ink centre meets the capitals' (`capMid` above the baseline). */
export function dropToBaseline(placed: PlacedIcon, capMid: number): number {
  return Math.round(capMid + (placed.ink.top + placed.ink.bottom) / 2);
}
