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
  tone?: "on";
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
  const edges = new Map<0 | 0.5, [Set<number>, Set<number>]>();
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
    edges.set(grid, [new Set(along[0]), new Set(along[1])]);
  }
  // Where each straight stroke line lands: a knob centred on one takes its centre from it.
  const lineAt: [Map<number, number>, Map<number, number>] = [new Map(), new Map()];
  const strokeMaps = maps.get(stroke % 2 === 1 ? 0.5 : 0);
  for (const part of def.parts.filter((p) => p.fill !== true)) {
    for (const sub of parseSubs(part.d)) {
      let at = sub.start;
      for (const s of sub.segs) {
        if (s.t === "L" && strokeMaps) {
          for (const i of [0, 1] as const) {
            if (s.to[i] === at[i] && s.to[1 - i] !== at[1 - i]) {
              lineAt[i].set(at[i], strokeMaps[i].get(at[i])!);
            }
          }
        }
        at = s.to;
      }
    }
  }
  // A filled knob's size takes the stroke's parity, a ring's diameter is even: either way it straddles the
  // line evenly.
  const onLine = (i: 0 | 1, centre: number, exact: number, parity = stroke % 2) => {
    const at = lineAt[i].get(centre);
    if (at === undefined) {
      return null;
    }
    const n = Math.max(1, Math.round(exact));
    // Between two sizes of the right parity it shrinks, keeping the drawing's gaps.
    return { at, n: n % 2 === parity ? n : exact > n || n === 1 ? n + 1 : n - 1 };
  };
  const blocks = fitBlocks(def, x, y, onLine);

  // A circle stays round: a stretch changes its diameter instead. Its extremes sit on the grid (pixel
  // edges for a fill, stroke centres for a stroke), so an odd diameter moves its centre half a pixel.
  // A dot or ring centred on a stroke line (a slider's knob, a commit) straddles it evenly, like a block
  // does, even when that leaves the icon half a pixel off the text, as a lone "−" is.
  const sizeCircle = (c: Pt, r: number, fill: boolean) => {
    const parity = fill ? stroke % 2 : 0;
    const lx = onLine(0, c[0], 2 * r * k, parity);
    const ly = onLine(1, c[1], 2 * r * ky, parity);
    return { lx, ly, d: (lx ?? ly)?.n ?? Math.max(1, Math.round(2 * r * k) + (opts.grow ?? 0)) };
  };
  // Equal circles in a row (the "more" dots) keep one step between them, as lines and blocks do.
  const rows = new Map<string, { frac: 0 | 0.5; cs: Pt[] }>();
  for (const part of def.parts) {
    const grid = gridOf(part);
    for (const sub of parseSubs(part.d)) {
      const circle = asCircle(sub);
      if (circle) {
        const { d } = sizeCircle(circle.c, circle.r, part.fill === true);
        const key = `${grid}|${d}`;
        const row = rows.get(key) ?? { frac: ((grid + d / 2) % 1) as 0 | 0.5, cs: [] };
        row.cs.push(circle.c);
        rows.set(key, row);
      }
    }
  }
  const centres = new Map(
    [...rows].map(([key, { frac, cs }]) => {
      const xs = cs.map((c) => c[0]);
      const ys = cs.map((c) => c[1]);
      return [key, [snapAxis(xs, xs, x, frac), snapAxis(ys, ys, y, frac)]] as const;
    }),
  );

  const parts = def.parts.map((part): FittedLines => {
    const fill = part.fill === true;
    const grid = gridOf(part);
    const [mx, my] = maps.get(grid)!;
    const [ex, ey] = edges.get(grid)!;
    const F = (p: Pt): Pt => [free(p[0], x), free(p[1], y)];
    // A fill's corner between two slanted edges (a triangle's tip, a tilted gear tooth) can't be sharp
    // wherever it goes: snapped on its own it only bends the shape off its symmetry, so it stays exact.
    const P = (p: Pt): Pt => (fill && !ex.has(p[0]) && !ey.has(p[1]) ? F(p) : [mx.get(p[0])!, my.get(p[1])!]);
    const round = (c: Pt, r: number): [Pt, number] => {
      const { lx, ly, d } = sizeCircle(c, r, fill);
      const frac = ((grid + d / 2) % 1) as 0 | 0.5;
      const row = centres.get(`${grid}|${d}`);
      return [[lx?.at ?? row?.[0].get(c[0]) ?? snap(c[0], x, frac), ly?.at ?? row?.[1].get(c[1]) ?? snap(c[1], y, frac)], d / 2];
    };
    const subs = parseSubs(part.d).map((sub): Sub => {
      const circle = asCircle(sub);
      if (circle) {
        return circleSub(...round(circle.c, circle.r));
      }
      const block = blocks.get(sub);
      if (block) {
        const [bx, by] = block;
        const at = (p: Pt): Pt => [bx ? bx.get(p[0])! : mx.get(p[0])!, by ? by.get(p[1])! : my.get(p[1])!];
        return { start: at(sub.start), segs: sub.segs.map((s) => ({ t: "L", to: at(s.to) })), closed: sub.closed };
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

/** A closed subpath of four axis-aligned corners: its two x and two y values. */
function asBlock(sub: Sub): [number[], number[]] | null {
  if (!sub.closed || !sub.segs.every((s) => s.t === "L")) {
    return null;
  }
  const pts = [sub.start, ...sub.segs.map((s) => s.to)];
  const xs = [...new Set(pts.map((p) => p[0]))].sort((a, b) => a - b);
  const ys = [...new Set(pts.map((p) => p[1]))].sort((a, b) => a - b);
  const square = pts.every((p, i) => i === 0 || p[0] === pts[i - 1][0] || p[1] === pts[i - 1][1]);
  return xs.length === 2 && ys.length === 2 && pts.length <= 5 && square ? [xs, ys] : null;
}

/**
 * Filled rectangles (knobs, dots, bars) fitted by size: each keeps `round(size × scale)` device pixels and
 * only its centre is snapped, so equal blocks stay equal and evenly spaced ones evenly spaced. An axis
 * where a block's edge is also a point of another shape stays with the shared snapping, so they still meet.
 */
function fitBlocks(
  def: IconDef,
  x: Axis,
  y: Axis,
  onLine: (axis: 0 | 1, centre: number, exact: number) => { at: number; n: number } | null,
): Map<Sub, [Map<number, number> | null, Map<number, number> | null]> {
  const all = def.parts.flatMap((part) => parseSubs(part.d).map((sub) => ({ sub, block: part.fill === true ? asBlock(sub) : null })));
  const shared: [Set<number>, Set<number>] = [new Set(), new Set()];
  for (const { sub, block } of all) {
    if (!block) {
      for (const p of [sub.start, ...sub.segs.map((s) => s.to)]) {
        shared[0].add(p[0]);
        shared[1].add(p[1]);
      }
    }
  }
  const out = new Map<Sub, [Map<number, number> | null, Map<number, number> | null]>();
  const ks = [x.k, y.k];
  // Each block's device size per axis; a knob on a stroke line straddles it, and a square stays square.
  const sizes = new Map(
    all.flatMap(({ sub, block }) => {
      if (!block) {
        return [];
      }
      const exact = [0, 1].map((i) => (block[i][1] - block[i][0]) * ks[i]);
      const lines = ([0, 1] as const).map((i) => onLine(i, (block[i][0] + block[i][1]) / 2, exact[i]));
      const square = Math.abs(exact[0] - exact[1]) < 1e-9;
      const forced = square ? (lines[0] ?? lines[1])?.n : undefined;
      return [[sub, [0, 1].map((i) => lines[i]?.n ?? forced ?? Math.max(1, Math.round(exact[i]))).concat()] as const];
    }),
  );
  const axes = [x, y].map((ax, i) => {
    const sized = all.filter(({ block }) => block && !block[i].some((v) => shared[i].has(v)));
    const centre = (b: [number[], number[]]) => (b[i][0] + b[i][1]) / 2;
    // Centres snapped per size parity: an even size centres on a pixel edge, an odd one on a pixel centre.
    const centres = new Map<number, Map<number, number>>();
    for (const odd of [0, 1]) {
      const cs = sized.filter(({ sub }) => sizes.get(sub)![i] % 2 === odd).map(({ block }) => centre(block!));
      centres.set(odd, snapAxis(cs, cs, ax, odd ? 0.5 : 0));
    }
    return new Map(
      sized.map(({ sub, block }) => {
        const [lo, hi] = block![i];
        const n = sizes.get(sub)![i];
        const line = onLine(i as 0 | 1, centre(block!), (hi - lo) * ax.k);
        const c = line ? line.at : centres.get(n % 2)!.get(centre(block!))!;
        return [sub, new Map([[lo, c - n / 2], [hi, c + n / 2]])] as const;
      }),
    );
  });
  for (const { sub, block } of all) {
    if (block && (axes[0].has(sub) || axes[1].has(sub))) {
      out.set(sub, [axes[0].get(sub) ?? null, axes[1].get(sub) ?? null]);
    }
  }
  return out;
}

/** Fits an icon (`fitLines`) and draws its strokes as filled outlines, so the screen fills every part. */
export function fitIcon(def: IconDef, opts: FitOptions): FittedIcon {
  const { w, h, parts } = fitLines(def, opts);
  return {
    w,
    h,
    stroke: opts.stroke,
    parts: parts.map((p, i) => ({
      ...(p.fill ? { d: pathText(p.subs), evenodd: p.evenodd } : { d: outline(p.subs, opts.stroke), evenodd: false }),
      ...(def.parts[i].tone && { tone: def.parts[i].tone }),
    })),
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
