/** A point in icon units (source) or device pixels (fitted). */
export type Pt = [number, number];

export type Seg =
  | { t: "L"; to: Pt }
  | { t: "A"; rx: number; ry: number; rot: number; large: number; sweep: number; to: Pt }
  | { t: "C"; c1: Pt; c2: Pt; to: Pt };

export interface Sub {
  start: Pt;
  segs: Seg[];
  closed: boolean;
}

/** A subpath flattened to points. */
export interface Polyline {
  pts: Pt[];
  closed: boolean;
}

const TOKEN = /[a-df-zA-DF-Z]|-?(?:\d+\.?\d*|\.\d+)(?:e[-+]?\d+)?/g;

/** Reads the path commands the icon set uses (M L H V A C Z, absolute or relative) into absolute subpaths. */
export function parsePath(d: string): Sub[] {
  const tokens = d.match(TOKEN) ?? [];
  const subs: Sub[] = [];
  let i = 0;
  let cmd = "";
  let cur: Pt = [0, 0];
  let sub: Sub | null = null;
  const num = () => {
    const v = Number(tokens[i++]);
    if (Number.isNaN(v)) {
      throw new Error(`icon path: number expected in "${d}"`);
    }
    return v;
  };
  while (i < tokens.length) {
    if (/[a-z]/i.test(tokens[i])) {
      cmd = tokens[i++];
    }
    const rel = cmd === cmd.toLowerCase();
    const at = (x: number, y: number): Pt => (rel ? [cur[0] + x, cur[1] + y] : [x, y]);
    switch (cmd.toUpperCase()) {
      case "M": {
        cur = at(num(), num());
        sub = { start: cur, segs: [], closed: false };
        subs.push(sub);
        cmd = rel ? "l" : "L";
        break;
      }
      case "L":
        cur = at(num(), num());
        sub!.segs.push({ t: "L", to: cur });
        break;
      case "H": {
        const x = num();
        cur = [rel ? cur[0] + x : x, cur[1]];
        sub!.segs.push({ t: "L", to: cur });
        break;
      }
      case "V": {
        const y = num();
        cur = [cur[0], rel ? cur[1] + y : y];
        sub!.segs.push({ t: "L", to: cur });
        break;
      }
      case "A": {
        const [rx, ry, rot, large, sweep] = [num(), num(), num(), num(), num()];
        cur = at(num(), num());
        sub!.segs.push({ t: "A", rx, ry, rot, large, sweep, to: cur });
        break;
      }
      case "C": {
        const c1 = at(num(), num());
        const c2 = at(num(), num());
        cur = at(num(), num());
        sub!.segs.push({ t: "C", c1, c2, to: cur });
        break;
      }
      case "Z":
        sub!.closed = true;
        cur = sub!.start;
        break;
      default:
        throw new Error(`icon path: unsupported command "${cmd}" in "${d}"`);
    }
  }
  return subs;
}

const fmt = (v: number) => String(Math.round(v * 1000) / 1000);
export const ptText = ([x, y]: Pt) => `${fmt(x)} ${fmt(y)}`;

/** Writes subpaths back as path data. */
export function pathText(subs: Sub[]): string {
  let d = "";
  for (const sub of subs) {
    d += `M${ptText(sub.start)}`;
    for (const s of sub.segs) {
      if (s.t === "L") {
        d += `L${ptText(s.to)}`;
      } else if (s.t === "A") {
        d += `A${fmt(s.rx)} ${fmt(s.ry)} ${s.rot} ${s.large} ${s.sweep} ${ptText(s.to)}`;
      } else {
        d += `C${ptText(s.c1)} ${ptText(s.c2)} ${ptText(s.to)}`;
      }
    }
    if (sub.closed) {
      d += "Z";
    }
  }
  return d;
}

/** Points per curve or arc when flattened. */
const STEPS = 24;

/** Points along a segment with the direction of travel at each (unit length), `from` included. */
export interface Samples {
  pts: Pt[];
  dirs: Pt[];
}

const unit = ([x, y]: Pt): Pt => {
  const len = Math.hypot(x, y);
  return [x / len, y / len];
};

/** Samples one segment starting at `from`: a line's two ends, an arc's or a curve's points with exact tangents. */
export function sample(from: Pt, s: Seg): Samples {
  if (s.t === "L") {
    const dir = unit([s.to[0] - from[0], s.to[1] - from[1]]);
    return { pts: [from, s.to], dirs: [dir, dir] };
  }
  if (s.t === "A") {
    const { cx, cy, rx, ry, a0, da } = arcCentre(from, s);
    const pts: Pt[] = [];
    const dirs: Pt[] = [];
    for (let i = 0; i <= STEPS; i++) {
      const a = a0 + (da * i) / STEPS;
      pts.push(i === 0 ? from : i === STEPS ? s.to : [cx + rx * Math.cos(a), cy + ry * Math.sin(a)]);
      dirs.push(unit([-rx * Math.sin(a) * Math.sign(da), ry * Math.cos(a) * Math.sign(da)]));
    }
    return { pts, dirs };
  }
  const p = [from, s.c1, s.c2, s.to];
  const pts: Pt[] = [];
  const dirs: Pt[] = [];
  for (let i = 0; i <= STEPS; i++) {
    const t = i / STEPS;
    const u = 1 - t;
    const b = [u * u * u, 3 * u * u * t, 3 * u * t * t, t * t * t];
    const db = [-3 * u * u, 3 * u * u - 6 * u * t, 6 * u * t - 3 * t * t, 3 * t * t];
    pts.push(i === 0 ? from : i === STEPS ? s.to : ([0, 1].map((k) => b.reduce((acc, w, j) => acc + w * p[j][k], 0)) as Pt));
    dirs.push(unit([0, 1].map((k) => db.reduce((acc, w, j) => acc + w * p[j][k], 0)) as Pt));
  }
  return { pts, dirs };
}

/** SVG arc to centre form (rotation 0, the only one the icon set uses): centre, radii, start angle and sweep. */
export function arcCentre(from: Pt, s: Extract<Seg, { t: "A" }>) {
  if (s.rot !== 0) {
    throw new Error("icon path: rotated arcs aren't supported");
  }
  let { rx, ry } = s;
  const to = s.to;
  const dx = (from[0] - to[0]) / 2;
  const dy = (from[1] - to[1]) / 2;
  const lambda = (dx * dx) / (rx * rx) + (dy * dy) / (ry * ry);
  if (lambda > 1) {
    rx *= Math.sqrt(lambda);
    ry *= Math.sqrt(lambda);
  }
  const num = rx * rx * ry * ry - rx * rx * dy * dy - ry * ry * dx * dx;
  const den = rx * rx * dy * dy + ry * ry * dx * dx;
  const co = (s.large === s.sweep ? -1 : 1) * Math.sqrt(Math.max(0, num / den));
  const cx = co * ((rx * dy) / ry) + (from[0] + to[0]) / 2;
  const cy = co * (-(ry * dx) / rx) + (from[1] + to[1]) / 2;
  const a0 = Math.atan2((from[1] - cy) / ry, (from[0] - cx) / rx);
  let da = Math.atan2((to[1] - cy) / ry, (to[0] - cx) / rx) - a0;
  if (s.sweep && da < 0) {
    da += 2 * Math.PI;
  } else if (!s.sweep && da > 0) {
    da -= 2 * Math.PI;
  }
  return { cx, cy, rx, ry, a0, da };
}

/** Flattens a subpath: arcs and curves become short lines. */
export function flatten(sub: Sub): Polyline {
  const pts: Pt[] = [sub.start];
  for (const s of sub.segs) {
    pts.push(...sample(pts[pts.length - 1], s).pts.slice(1));
  }
  if (sub.closed) {
    const [a, b] = [pts[0], pts[pts.length - 1]];
    if (a[0] === b[0] && a[1] === b[1] && pts.length > 1) {
      pts.pop();
    }
  }
  return { pts, closed: sub.closed };
}
