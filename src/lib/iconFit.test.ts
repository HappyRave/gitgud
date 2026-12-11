import { describe, expect, it } from "vitest";
import { fitIcon, fitLines, strokeFor, symRound } from "$lib/iconFit";
import { arcCentre, parsePath, pathText, type Sub } from "$lib/iconPath";
import { ICONS, type IconDef } from "$lib/icons";

const SCALES = [1, 1.25, 1.5, 1.75, 2, 2.5, 3];

describe("symRound", () => {
  it("rounds to whole numbers away from zero on ties, symmetrically", () => {
    expect([symRound(2.5, 0), symRound(-2.5, 0), symRound(2.4, 0), symRound(-2.6, 0)]).toEqual([3, -3, 2, -3]);
  });

  it("rounds onto half numbers, and puts 0 on the upper / left half", () => {
    expect([symRound(2.9, 0.5), symRound(-2.1, 0.5), symRound(0, 0.5), symRound(0.2, 0.5)]).toEqual([2.5, -2.5, -0.5, 0.5]);
  });
});

/** Every point a fitted path passes through (subpath starts and segment ends; not curve controls); a circle or a lone arc by its circle's extremes. */
const points = (subs: Sub[]) =>
  subs.flatMap((s): [number, number][] => {
    const [a] = s.segs;
    if (s.segs.every((x) => x.t === "A") && a.t === "A" && s.segs.length <= 2) {
      const { cx, cy, rx } = arcCentre(s.start, a);
      return [
        [cx - rx, cy - rx],
        [cx + rx, cy + rx],
      ];
    }
    return [s.start, ...s.segs.map((x) => x.to)];
  });
const frac = (v: number) => Math.round(((v % 1) + 1) * 1000) % 1000;
const lines = (def: IconDef, opts: Parameters<typeof fitLines>[1]) => {
  const f = fitLines(def, opts);
  return { ...f, d: f.parts.map((p) => pathText(p.subs)).join("") };
};

describe("fitLines", () => {
  it("keeps a 100 % icon that already sits on the grid as it is", () => {
    const f = lines(ICONS.remove, { scale: 1, stroke: 1, parity: 1 });
    expect([f.w, f.h, f.d]).toEqual([11, 11, "M1.5 5.5L9.5 5.5"]);
  });

  it("puts a centred line on the upper of the two middle rows when the box must be even", () => {
    const f = lines(ICONS.remove, { scale: 1, stroke: 1, parity: 0 });
    expect([f.h, f.d]).toEqual([12, "M1.5 5.5L9.5 5.5"]);
  });

  it("scales by whole pixels and keeps the centre column a pixel centre for odd strokes", () => {
    const f = lines(ICONS.add, { scale: 1.25, stroke: 1, parity: 1 });
    expect([f.w, f.h, f.d]).toEqual([15, 15, "M7.5 2.5L7.5 12.5M2.5 7.5L12.5 7.5"]);
  });

  it("puts even strokes on pixel edges", () => {
    const f = lines(ICONS.add, { scale: 1.5, stroke: 2, parity: 0 });
    expect([f.w, f.h, f.d]).toEqual([18, 18, "M9 3L9 15M3 9L15 9"]);
  });

  it("keeps the drawing symmetric about its centre", () => {
    const f = fitLines(ICONS.close, { scale: 1.75, stroke: 2, parity: 1 });
    const [a, b, c, e] = points(f.parts[0].subs);
    expect(a[0] + b[0]).toBe(f.w);
    expect(c[0] + e[0]).toBe(f.w);
    expect(a[1] + b[1]).toBe(f.h);
  });

  it("centres an icon that sits low in its box on its own drawing", () => {
    const f = fitLines(ICONS.folder, { scale: 1, stroke: 1, parity: 1 });
    const ys = points(f.parts[0].subs).map((p) => p[1]);
    expect(Math.min(...ys) + Math.max(...ys)).toBe(f.h);
  });

  it("keeps circles round and gives a stretch to their diameter", () => {
    const plain = fitLines(ICONS.dot, { scale: 1, stroke: 1, parity: 1 }).parts[0].subs[0];
    const grown = fitLines(ICONS.dot, { scale: 1, stroke: 1, parity: 1, grow: 1 }).parts[0].subs[0];
    const size = (s: Sub) => (s.segs[0].t === "A" ? [s.segs[0].rx, s.segs[0].ry] : []);
    expect(size(grown)).toEqual(size(plain).map((r) => r + 0.5));
  });

  it("keeps a lone arc's sweep inside the box, centred on its circle", () => {
    for (const scale of SCALES) {
      const f = fitLines(ICONS.refresh, { scale, stroke: strokeFor(scale), parity: 1 });
      const arc = f.parts[0].subs[0];
      const a = arc.segs[0];
      if (a.t !== "A") {
        throw new Error("refresh should start with its arc");
      }
      const { cx, cy, rx } = arcCentre(arc.start, a);
      expect(Math.hypot(a.to[0] - cx, a.to[1] - cy)).toBeCloseTo(rx, 9);
      expect(cx - rx - strokeFor(scale) / 2).toBeGreaterThanOrEqual(0);
      expect(cy + rx + strokeFor(scale) / 2).toBeLessThanOrEqual(f.h);
    }
  });

  it("refuses a stroke that isn't a whole number of device pixels", () => {
    expect(() => fitLines(ICONS.add, { scale: 1.25, stroke: 1.25, parity: 0 })).toThrow(/whole number/);
  });

  it("gives the box the asked parity and grows it on demand", () => {
    for (const scale of SCALES) {
      for (const parity of [0, 1] as const) {
        expect(fitLines(ICONS.pull, { scale, stroke: strokeFor(scale), parity }).h % 2).toBe(parity);
      }
    }
    const plain = fitLines(ICONS.pull, { scale: 1, stroke: 1, parity: 1 });
    const grown = fitLines(ICONS.pull, { scale: 1, stroke: 1, parity: 1, grow: 2 });
    expect(grown.h).toBe(plain.h + 2);
  });

  it("spaces the list's three bars evenly at every scale", () => {
    for (const scale of SCALES) {
      for (const parity of [0, 1] as const) {
        const f = fitLines(ICONS.list, { scale, stroke: strokeFor(scale), parity });
        const [a, b, c] = [...new Set(points(f.parts[0].subs).map((p) => p[1]))].sort((p, q) => p - q);
        expect({ scale, parity, gaps: c - b }).toEqual({ scale, parity, gaps: b - a });
      }
    }
  });

  it("keeps evenly spaced parallel lines evenly spaced in every icon", () => {
    // Where each straight line of a drawing runs: [x, line's x] for vertical ones, [y, ...] for horizontal.
    const linesOf = (subs: Sub[]) =>
      subs
        .filter((sub) => !sub.segs.every((s) => s.t === "A"))
        .flatMap((sub) => {
          const out: [number, number][] = [];
          let at = sub.start;
          for (const s of sub.segs) {
            if (s.t === "L" && s.to[0] === at[0]) {
              out.push([0, at[0]]);
            } else if (s.t === "L" && s.to[1] === at[1]) {
              out.push([1, at[1]]);
            }
            at = s.to;
          }
          return out;
        });
    for (const [name, def] of Object.entries(ICONS) as [string, IconDef][]) {
      const src = linesOf(def.parts.flatMap((part) => parsePath(part.d)));
      for (const scale of SCALES) {
        for (const parity of [0, 1] as const) {
          const fit = linesOf(fitLines(def, { scale, stroke: strokeFor(scale), parity }).parts.flatMap((part) => part.subs));
          for (const axis of [0, 1]) {
            const at = new Map(src.flatMap(([a, v], i) => (a === axis ? [[v, fit[i][1]] as const] : [])));
            const vs = [...at.keys()].sort((p, q) => p - q);
            for (let i = 0; i + 2 < vs.length; i++) {
              if (Math.abs(vs[i + 2] - vs[i + 1] - (vs[i + 1] - vs[i])) < 1e-9) {
                const [a, b, c] = [at.get(vs[i])!, at.get(vs[i + 1])!, at.get(vs[i + 2])!];
                expect({ name, scale, parity, axis, gap: c - b }).toEqual({ name, scale, parity, axis, gap: b - a });
              }
            }
          }
        }
      }
    }
  });

  it("lands every point of every icon on its grid, at every scale and parity", () => {
    for (const [name, def] of Object.entries(ICONS) as [string, IconDef][]) {
      for (const scale of SCALES) {
        const stroke = strokeFor(scale);
        for (const parity of [0, 1] as const) {
          for (const part of fitLines(def, { scale, stroke, parity }).parts) {
            // Fill edges on pixel edges; stroke centres on pixel centres (odd strokes) or edges (even).
            const want = part.fill || stroke % 2 === 0 ? 0 : 500;
            for (const [x, y] of points(part.subs)) {
              expect({ name, scale, parity, x: frac(x), y: frac(y) }).toEqual({ name, scale, parity, x: want, y: want });
            }
          }
        }
      }
    }
  });
});

describe("fitIcon", () => {
  it("draws strokes as filled outlines", () => {
    const f = fitIcon(ICONS.remove, { scale: 1, stroke: 1, parity: 1 });
    expect(f).toMatchObject({ w: 11, h: 11, stroke: 1 });
    expect(f.parts).toHaveLength(1);
    expect(f.parts[0].evenodd).toBe(false);
    expect(f.parts[0].d.startsWith("M1.5 6L9.5 6L9.5 5L1.5 5Z")).toBe(true);
  });

  it("keeps fills as they are", () => {
    const f = fitIcon(ICONS.dot, { scale: 1, stroke: 1, parity: 1 });
    expect(f.parts[0].d).toMatch(/^M\S+ \S+A/);
  });
});

describe("strokeFor", () => {
  it("rounds the 1 px line to whole device pixels, never below one", () => {
    expect(SCALES.map(strokeFor)).toEqual([1, 1, 2, 2, 2, 3, 3]);
  });
});
