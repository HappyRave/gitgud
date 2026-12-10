import type { FittedIcon } from "$lib/iconFit";
import { flatten, parsePath, type Polyline, type Pt } from "$lib/iconPath";

/** Where the ink starts and ends, in device pixels from the icon's top, read to a fraction of a pixel. */
export interface Ink {
  top: number;
  bottom: number;
}

/** Samples per pixel side. */
const SS = 8;
/** Coverage below this is antialiasing bleed, not an edge. */
const FAINT = 0.1;

/**
 * Ink edges from a profile of the strongest coverage in each row (0–1): an edge row covered `p` puts the
 * edge `1 - p` into it, which is how an antialiased edge reads to the eye and doesn't flip on a threshold.
 * The screen guard reads real pixels the same way.
 */
export function inkEdges(profile: number[]): Ink | null {
  const first = profile.findIndex((p) => p >= FAINT);
  if (first < 0) {
    return null;
  }
  let last = profile.length - 1;
  while (profile[last] < FAINT) {
    last--;
  }
  return { top: first + 1 - profile[first], bottom: last + profile[last] };
}

/** Marks the samples of the row at height `y` that a filled part covers, one scanline at a time. */
function scan(lines: Polyline[], evenodd: boolean, y: number, row: Uint8Array) {
  const cross: [number, number][] = [];
  for (const { pts } of lines) {
    for (let i = 0; i < pts.length; i++) {
      const a: Pt = pts[i];
      const b: Pt = pts[(i + 1) % pts.length];
      if (a[1] <= y !== b[1] <= y) {
        cross.push([a[0] + ((y - a[1]) / (b[1] - a[1])) * (b[0] - a[0]), b[1] > a[1] ? 1 : -1]);
      }
    }
  }
  cross.sort((p, q) => p[0] - q[0]);
  let wind = 0;
  for (let i = 0; i < cross.length - 1; i++) {
    wind += cross[i][1];
    if (evenodd ? wind % 2 === 0 : wind === 0) {
      continue;
    }
    // Samples sit at (j + 0.5) / SS; mark those between this crossing and the next.
    const from = Math.max(0, Math.ceil(cross[i][0] * SS - 0.5));
    const to = Math.min(row.length - 1, Math.floor(cross[i + 1][0] * SS - 0.5));
    for (let j = from; j <= to; j++) {
      row[j] = 1;
    }
  }
}

const cache = new WeakMap<FittedIcon, Ink>();

/**
 * A fitted icon's ink edges, from its geometry: each pixel is sampled 8 × 8 for its coverage, then read
 * by `inkEdges`. The icon is all fills, which the screen rasterizes to the same coverage.
 */
export function inkRows(icon: FittedIcon): Ink {
  const hit = cache.get(icon);
  if (hit) {
    return hit;
  }
  const parts = icon.parts.map((part) => ({ evenodd: part.evenodd, lines: parsePath(part.d).map(flatten) }));
  const row = new Uint8Array(icon.w * SS);
  const counts = new Uint16Array(icon.w);
  const profile: number[] = [];
  for (let y = 0; y < icon.h; y++) {
    counts.fill(0);
    for (let sy = 0; sy < SS; sy++) {
      row.fill(0);
      for (const { evenodd, lines } of parts) {
        scan(lines, evenodd, y + (sy + 0.5) / SS, row);
      }
      for (let j = 0; j < row.length; j++) {
        counts[Math.floor(j / SS)] += row[j];
      }
    }
    profile.push(Math.max(...counts) / (SS * SS));
  }
  const ink = inkEdges(profile);
  if (!ink) {
    throw new Error("inkRows: the fitted icon inks no pixel");
  }
  cache.set(icon, ink);
  return ink;
}
