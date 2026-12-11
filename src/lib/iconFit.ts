import { outline } from "$lib/iconOutline";
import { arcCentre, flatten, parsePath, pathText, type Pt, type Seg, type Sub } from "$lib/iconPath";
import type { IconDef } from "$lib/icons";

export interface FitOptions {
  /** Device pixels per CSS pixel (`devicePixelRatio`). */
  scale: number;
  /** Stroke width in device pixels; whole numbers only. */
  stroke: number;
  /** Ink height parity the vertical centre is placed for (0 even: centre on a pixel edge; 1 odd: on a pixel centre). */
  parity: 0 | 1;
  /** Vertical stretch in device pixels on top of the plain scale (the fitter's way to move an asymmetric icon's centre). */
  grow?: number;
}

/** One part of an icon in device pixels: stroke centrelines, or a filled shape. */
export interface FittedLines {
  subs: Sub[];
  fill: boolean;
  evenodd: boolean;
}

export interface FittedPart {
  d: string;
  evenodd: boolean;
}

/** An icon as filled shapes in whole device pixels: show it at `w / scale` × `h / scale` CSS pixels. */
export interface FittedIcon {
  w: number;
  h: number;
  stroke: number;
  parts: FittedPart[];
}

/** Rounds `d` to the nearest value of `n + frac`, symmetrically about 0; an exact 0 on a half grid goes to -0.5. */
export function symRound(d: number, frac: 0 | 0.5): number {
  const a = Math.abs(d);
  const r = frac === 0 ? Math.floor(a + 0.5) : Math.floor(a) + 0.5;
  if (d === 0) {
    return -r;
  }
  return Math.sign(d) * r;
}

/** One axis of the fit: source centre `m`, device origin `o`, device pixels per unit `k`. */
interface Axis {
  m: number;
  o: number;
  k: number;
}

function snap(v: number, ax: Axis, grid: 0 | 0.5): number {
  // The device value o + d' must end in `grid`; d' then lives on the grid shifted by o's own fraction.
  const frac = (((grid - (ax.o % 1)) % 1) + 1) % 1 === 0.5 ? 0.5 : 0;
  return ax.o + symRound((v - ax.m) * ax.k, frac);
}

const free = (v: number, ax: Axis) => ax.o + (v - ax.m) * ax.k;

/**
 * Snaps every source value of one axis, keeping evenly spaced parallel lines (a list's three bars) evenly
 * spaced: each run of three or more `lines` takes one whole-pixel step, placed as a block around its centre.
 */
function snapAxis(values: number[], lines: number[], ax: Axis, grid: 0 | 0.5): Map<number, number> {
  const out = new Map(values.map((v) => [v, snap(v, ax, grid)]));
  const vs = [...new Set(lines)].sort((a, b) => a - b);
  let i = 0;
  while (i + 2 < vs.length) {
    const gap = vs[i + 1] - vs[i];
    let j = i + 1;
    while (j + 1 < vs.length && Math.abs(vs[j + 1] - vs[j] - gap) < 1e-9) {
      j++;
    }
    if (j - i >= 2) {
      const step = Math.max(1, Math.round(gap * ax.k));
      const span = (j - i) * step;
      // The run's centre is on the values' grid when its span is even, else half a pixel off it.
      const first = snap((vs[i] + vs[j]) / 2, ax, span % 2 === 0 ? grid : grid === 0 ? 0.5 : 0) - span / 2;
      for (let n = i; n <= j; n++) {
        out.set(vs[n], first + (n - i) * step);
      }
      i = j;
    } else {
      i++;
    }
  }
  return out;
}

/** A pair of half-circle arcs that starts at (cx - r, cy): the icon set's `circle()` helper. */
function asCircle(sub: Sub): { c: Pt; r: number } | null {
  const [a, b] = sub.segs;
  if (sub.segs.length !== 2 || a.t !== "A" || b.t !== "A" || a.rx !== a.ry) {
    return null;
  }
  const r = a.rx;
  const [x, y] = sub.start;
  const close = (p: Pt, q: Pt) => Math.abs(p[0] - q[0]) < 1e-6 && Math.abs(p[1] - q[1]) < 1e-6;
  if (!close(a.to, [x + 2 * r, y]) || !close(b.to, [x, y])) {
    return null;
  }
  return { c: [x + r, y], r };
}

function circleSub([cx, cy]: Pt, r: number): Sub {
  const arc = (to: Pt): Seg => ({ t: "A", rx: r, ry: r, rot: 0, large: 1, sweep: 0, to });
  return { start: [cx - r, cy], segs: [arc([cx + r, cy]), arc([cx - r, cy])], closed: true };
}

/** A subpath that is one circular arc and nothing else (a refresh sweep), in centre form. */
function asLoneArc(sub: Sub) {
  const [a] = sub.segs;
  if (sub.segs.length !== 1 || a.t !== "A" || a.rx !== a.ry || sub.closed) {
    return null;
  }
  return { ...arcCentre(sub.start, a), large: a.large, sweep: a.sweep };
}

/** Device size along one axis: the plain size, moved by one pixel when needed to give the origin the wanted fraction. */
function sizeFor(box: number, k: number, oddCentre: boolean): number {
  const n = Math.round(box * k);
  return n % 2 === (oddCentre ? 1 : 0) ? n : n + 1;
}

/**
 * Fits an icon's geometry onto the device pixel grid. Every stroke centre lands on a pixel centre (odd
 * widths) or a pixel edge (even widths), every fill edge on a pixel edge, and the drawing stays symmetric
 * about its own centre, which sits on a pixel centre or edge as `parity` asks.
 */
export function fitLines(def: IconDef, opts: FitOptions): { w: number; h: number; parts: FittedLines[] } {
  const { scale, stroke, parity } = opts;
  if (!Number.isInteger(stroke) || stroke < 1) {
    throw new Error(`fitIcon: stroke must be a whole number of device pixels, got ${stroke}`);
  }
  const k = scale;
  const ky = k + (opts.grow ?? 0) / def.box;
  // Horizontally an odd stroke's centre column is a pixel centre; vertically the origin follows the parity.
  const w = sizeFor(def.box, k, stroke % 2 === 1);
  const h = sizeFor(def.box, ky, parity === 1);
  // Rounded symmetrically about the drawing's own centre, which isn't always the box's (a folder sits low).
  const [cx, cy] = centreOf(def);
  const x: Axis = { m: cx, o: w / 2, k };
  const y: Axis = { m: cy, o: h / 2, k: ky };

  const gridOf = (part: IconDef["parts"][number]): 0 | 0.5 => (part.fill !== true && stroke % 2 === 1 ? 0.5 : 0);
  // Points of the same grid share one map per axis, so a value lands in the same place in every part.
  const maps = new Map<0 | 0.5, [Map<number, number>, Map<number, number>]>();
  for (const grid of new Set(def.parts.map(gridOf))) {
    const subs = def.parts
      .filter((part) => gridOf(part) === grid)
      .flatMap((part) => parseSubs(part.d))
      .filter((sub) => !asCircle(sub) && !asLoneArc(sub));
    const pts = subs.flatMap((sub) => [sub.start, ...sub.segs.map((s) => s.to)]);
    // Where straight lines run along an axis: a horizontal line's y, a vertical line's x.
    const along: [number[], number[]] = [[], []];
    for (const sub of subs) {
      let at = sub.start;
      for (const s of sub.segs) {
        if (s.t === "L") {
          if (s.to[0] === at[0]) {
            along[0].push(at[0]);
          } else if (s.to[1] === at[1]) {
            along[1].push(at[1]);
          }
        }
        at = s.to;
      }
    }
    maps.set(grid, [
      snapAxis(pts.map((p) => p[0]), along[0], x, grid),
      snapAxis(pts.map((p) => p[1]), along[1], y, grid),
    ]);
  }

  const parts = def.parts.map((part): FittedLines => {
    const fill = part.fill === true;
    const grid = gridOf(part);
    const [mx, my] = maps.get(grid)!;
    const P = (p: Pt): Pt => [mx.get(p[0])!, my.get(p[1])!];
    const F = (p: Pt): Pt => [free(p[0], x), free(p[1], y)];
    // A circle stays round: a stretch changes its diameter instead. Its extremes sit on the grid (pixel
    // edges for a fill, stroke centres for a stroke), so an odd diameter moves its centre half a pixel.
    const round = (c: Pt, r: number): [Pt, number] => {
      const diameter = Math.max(1, Math.round(2 * r * k) + (opts.grow ?? 0));
      const frac = ((grid + diameter / 2) % 1) as 0 | 0.5;
      return [[snap(c[0], x, frac), snap(c[1], y, frac)], diameter / 2];
    };
    const subs = parseSubs(part.d).map((sub): Sub => {
      const circle = asCircle(sub);
      if (circle) {
        return circleSub(...round(circle.c, circle.r));
      }
      const arc = asLoneArc(sub);
      if (arc) {
        // Fitted as its circle, so the sweep's extremes are crisp; the ends keep their angles.
        const [[ux, uy], r] = round([arc.cx, arc.cy], arc.rx);
        const at = (a: number): Pt => [ux + r * Math.cos(a), uy + r * Math.sin(a)];
        return { start: at(arc.a0), segs: [{ t: "A", rx: r, ry: r, rot: 0, large: arc.large, sweep: arc.sweep, to: at(arc.a0 + arc.da) }], closed: false };
      }
      const segs = sub.segs.map((s): Seg => {
        if (s.t === "L") {
          return { t: "L", to: P(s.to) };
        }
        if (s.t === "A") {
          return { ...s, rx: s.rx * k, ry: s.ry * ky, to: P(s.to) };
        }
        return { t: "C", c1: F(s.c1), c2: F(s.c2), to: P(s.to) };
      });
      return { start: P(sub.start), segs, closed: sub.closed };
    });
    return { subs, fill, evenodd: part.evenodd === true };
  });
  return { w, h, parts };
}

/** Fits an icon (`fitLines`) and draws its strokes as filled outlines, so the screen fills every part. */
export function fitIcon(def: IconDef, opts: FitOptions): FittedIcon {
  const { w, h, parts } = fitLines(def, opts);
  return {
    w,
    h,
    stroke: opts.stroke,
    parts: parts.map((p) => (p.fill ? { d: pathText(p.subs), evenodd: p.evenodd } : { d: outline(p.subs, opts.stroke), evenodd: false })),
  };
}

/** Centre of everything an icon draws through (arcs and curves included), in icon units. */
function centreOf(def: IconDef): Pt {
  const xs: number[] = [];
  const ys: number[] = [];
  for (const part of def.parts) {
    for (const sub of parseSubs(part.d)) {
      for (const [px, py] of flatten(sub).pts) {
        xs.push(px);
        ys.push(py);
      }
    }
  }
  return [(Math.min(...xs) + Math.max(...xs)) / 2, (Math.min(...ys) + Math.max(...ys)) / 2];
}

const subCache = new Map<string, Sub[]>();
function parseSubs(d: string): Sub[] {
  let subs = subCache.get(d);
  if (!subs) {
    subs = parsePath(d);
    subCache.set(d, subs);
  }
  return subs;
}

/** Stroke width in device pixels for the icon set's 1 px lines at `scale`. */
export function strokeFor(scale: number): number {
  return Math.max(1, Math.round(scale));
}
