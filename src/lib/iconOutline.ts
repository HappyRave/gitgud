import { ptText, sample, type Pt, type Samples, type Sub } from "$lib/iconPath";

/** Sides of a round join or end. */
const DISC = 32;

/** A polygon as path data. Every polygon here winds the same way, so a non-zero fill unites them. */
const poly = (pts: Pt[]) => `M${pts.map(ptText).join("L")}Z`;

function disc([cx, cy]: Pt, r: number): string {
  const pts: Pt[] = [];
  for (let i = 0; i < DISC; i++) {
    const a = (-2 * Math.PI * i) / DISC;
    pts.push([cx + r * Math.cos(a), cy + r * Math.sin(a)]);
  }
  return poly(pts);
}

/** A band of half-width `r` along a sampled segment, offset along the exact normals. */
function band({ pts, dirs }: Samples, r: number): string {
  const left: Pt[] = [];
  const right: Pt[] = [];
  pts.forEach(([x, y], i) => {
    const [dx, dy] = dirs[i];
    left.push([x - dy * r, y + dx * r]);
    right.push([x + dy * r, y - dx * r]);
  });
  return poly([...left, ...right.reverse()]);
}

/**
 * Turns stroked subpaths into filled outlines: a band along each segment (an arc or curve bends inside
 * one band) and a disc at each corner and open end (round joins and ends). Filled shapes rasterize
 * exactly; strokes don't (Skia draws a 1 px round end like a butt end once the stroke is scaled).
 */
export function outline(subs: Sub[], width: number): string {
  const r = width / 2;
  let d = "";
  for (const sub of subs) {
    const runs: Samples[] = [];
    let from = sub.start;
    const add = (to: Pt, s: Samples) => {
      if (to[0] !== from[0] || to[1] !== from[1]) {
        runs.push(s);
      }
      from = to;
    };
    for (const seg of sub.segs) {
      add(seg.to, sample(from, seg));
    }
    if (sub.closed) {
      add(sub.start, sample(from, { t: "L", to: sub.start }));
    }
    if (runs.length === 0) {
      d += disc(sub.start, r);
      continue;
    }
    for (const s of runs) {
      d += band(s, r);
    }
    const corners = runs.map((s) => s.pts[0]);
    if (!sub.closed) {
      const last = runs[runs.length - 1].pts;
      corners.push(last[last.length - 1]);
    }
    for (const c of corners) {
      d += disc(c, r);
    }
  }
  return d;
}
