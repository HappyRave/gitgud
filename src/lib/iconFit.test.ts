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

/** `points`, less a fill's corners between two slanted edges (a triangle's tip), which stay where they're drawn. */
const gridPoints = (subs: Sub[], fill: boolean) =>
  fill
    ? subs.flatMap((s) => {
        const pts = points([s]);
        if (s.segs.every((x) => x.t === "A")) {
          return pts;
        }
        const ring = s.closed && pts.length > 1 && pts.at(-1)![0] === pts[0][0] && pts.at(-1)![1] === pts[0][1] ? pts.slice(0, -1) : pts;
        return ring.filter((p, i) => {
          const near = [ring[(i + ring.length - 1) % ring.length], ring[(i + 1) % ring.length]];
          return near.some((q) => q !== p && (q[0] === p[0] || q[1] === p[1]));
        });
      })
    : points(subs);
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
    // Filled rectangles are fitted by size instead (the next test), so their edges are left out here.
    const block = (sub: Sub) => {
      const ps = [sub.start, ...sub.segs.map((s) => s.to)];
      return sub.closed && sub.segs.every((s) => s.t === "L") && new Set(ps.map((p) => p[0])).size === 2 && new Set(ps.map((p) => p[1])).size === 2;
    };
    const lineSubs = (parts: { fill?: boolean; subs: Sub[] }[]) => parts.flatMap((part) => part.subs.filter((sub) => !(part.fill && block(sub))));
    for (const [name, def] of Object.entries(ICONS) as [string, IconDef][]) {
      const src = linesOf(lineSubs(def.parts.map((part) => ({ fill: part.fill, subs: parsePath(part.d) }))));
      for (const scale of SCALES) {
        for (const parity of [0, 1] as const) {
          const fit = linesOf(lineSubs(fitLines(def, { scale, stroke: strokeFor(scale), parity }).parts));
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

  it("draws equal filled rectangles at one device size, evenly spaced, at every scale", () => {
    // Two knobs side by side that don't mirror each other, and the grip's six dots.
    const knobs: IconDef = { box: 11, parts: [{ d: "M5 1.5h2v3h-2zM3 6.5h2v3h-2z", fill: true }] };
    for (const def of [knobs, ICONS.grip]) {
      for (const scale of SCALES) {
        const subs = fitLines(def, { scale, stroke: strokeFor(scale), parity: 1 }).parts[0].subs;
        const boxes = subs.map((s) => {
          const ps = points([s]);
          const xs = ps.map((p) => p[0]);
          const ys = ps.map((p) => p[1]);
          return { w: Math.max(...xs) - Math.min(...xs), h: Math.max(...ys) - Math.min(...ys), x: Math.min(...xs), y: Math.min(...ys) };
        });
        expect(new Set(boxes.map((b) => `${b.w}×${b.h}`)).size, `${scale}`).toBe(1);
        if (def === ICONS.grip) {
          const rows = [...new Set(boxes.map((b) => b.y))].sort((a, b) => a - b);
          expect(rows[1] - rows[0], `${scale}`).toBe(rows[2] - rows[1]);
        }
      }
    }
  });

  it("centres the settings sliders' rings on their lines, equal, at every scale", () => {
    for (const scale of SCALES) {
      const [lines, top, bottom] = fitLines(ICONS.settings, { scale, stroke: strokeFor(scale), parity: 1 }).parts;
      const ys = [...new Set(lines.subs.map((s) => s.start[1]))].sort((a, b) => a - b);
      const ring = (part: typeof top) => {
        const { cx, cy, rx } = arcCentre(part.subs[0].start, part.subs[0].segs[0] as Extract<Sub["segs"][number], { t: "A" }>);
        return { cx, cy, d: 2 * rx };
      };
      const [a, b] = [ring(top), ring(bottom)];
      expect({ scale, top: a.cy, bottom: b.cy, d: b.d }).toEqual({ scale, top: ys[0], bottom: ys[1], d: a.d });
    }
  });

  it("keeps the warning's ! a bar, a gap and a dot, on the triangle's centre line, at every scale", () => {
    for (const scale of SCALES) {
      const { w, parts } = fitLines(ICONS.warning, { scale, stroke: strokeFor(scale), parity: 1 });
      const [, bar, dot] = parts[0].subs.map((s) => {
        const ps = points([s]);
        return { x0: Math.min(...ps.map((p) => p[0])), x1: Math.max(...ps.map((p) => p[0])), y0: Math.min(...ps.map((p) => p[1])), y1: Math.max(...ps.map((p) => p[1])) };
      });
      expect({ scale, gap: dot.y0 - bar.y1 >= 1 }).toEqual({ scale, gap: true });
      expect({ scale, bar: (bar.x0 + bar.x1) / 2, dot: (dot.x0 + dot.x1) / 2 }).toEqual({ scale, bar: w / 2, dot: w / 2 });
    }
  });

  it("keeps a tick box's tick and dash centred in the box, at every scale", () => {
    const centre = (d: string) => {
      const pts = points(parsePath(d));
      const xs = pts.map((p) => p[0]);
      const ys = pts.map((p) => p[1]);
      return [(Math.min(...xs) + Math.max(...xs)) / 2, (Math.min(...ys) + Math.max(...ys)) / 2];
    };
    for (const name of ["boxOn", "boxPart"] as const) {
      for (const scale of SCALES) {
        const [box, mark] = fitIcon(ICONS[name], { scale, stroke: strokeFor(scale), parity: 1 }).parts.map((p) => centre(p.d));
        const off = [mark[0] - box[0], mark[1] - box[1]];
        expect(off.every((v) => Math.abs(v) <= 0.5), `${name} at ${scale}: ${off}`).toBe(true);
      }
    }
  });

  it("keeps the more icon's three dots equal and evenly spaced, at every scale", () => {
    for (const scale of SCALES) {
      const subs = fitLines(ICONS.more, { scale, stroke: strokeFor(scale), parity: 1 }).parts[0].subs;
      const dots = subs.map((s) => arcCentre(s.start, s.segs[0] as Extract<Sub["segs"][number], { t: "A" }>));
      const [a, b, c] = dots.map((d) => d.cx).sort((p, q) => p - q);
      expect({ scale, step: c - b }).toEqual({ scale, step: b - a });
      expect(new Set(dots.map((d) => d.rx)).size, `${scale}`).toBe(1);
    }
  });

  it("centres a knob on its line and keeps it square, at every scale", () => {
    const slider: IconDef = { box: 11, parts: [{ d: "M1 3H10" }, { d: "M6 1.5h3v3h-3z", fill: true }] };
    for (const scale of SCALES) {
      const stroke = strokeFor(scale);
      const [line, knob] = fitLines(slider, { scale, stroke, parity: 1 }).parts;
      const lineY = line.subs[0].start[1];
      const ys = points(knob.subs).map((p) => p[1]);
      const xs = points(knob.subs).map((p) => p[0]);
      const [top, bottom] = [Math.min(...ys), Math.max(...ys)];
      expect({ scale, above: lineY - top }).toEqual({ scale, above: bottom - lineY });
      expect({ scale, w: Math.max(...xs) - Math.min(...xs) }).toEqual({ scale, w: bottom - top });
    }
  });

  it("keeps a fill's slanted corners where they're drawn, so a triangle stays symmetric", () => {
    for (const scale of SCALES) {
      const { w, parts } = fitLines(ICONS.warning, { scale, stroke: strokeFor(scale), parity: 1 });
      const [tip] = parts[0].subs[0].start;
      expect({ scale, tip }).toEqual({ scale, tip: w / 2 });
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
            for (const [x, y] of gridPoints(part.subs, part.fill)) {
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
