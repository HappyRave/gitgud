import type { VitalsSample } from "$lib/api";

/** Two samples further apart than this have a hole between them. */
export const GAP_MS = 15_000;
const MB = 1024 * 1024;
const MEMORY_STEP = 512 * MB;

/** A stretch of time, in Unix ms. */
export interface Span {
  from: number;
  to: number;
}

/** `x` is 0–1 across the span. */
export interface Point {
  x: number;
  value: number;
}

export type Read = (sample: VitalsSample) => number;

export const memoryOf: Read = (s) => s.appBytes + s.viewBytes + s.gitBytes;

/** The colour step of a CPU share: amber above 50 %, orange above 85 %. */
export function cpuLevel(cpu: number): "" | "hot" | "burn" {
  return cpu > 85 ? "burn" : cpu > 50 ? "hot" : "";
}

/** Index of the first sample at `at` or later. */
function firstFrom(samples: VitalsSample[], at: number): number {
  let lo = 0;
  let hi = samples.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (samples[mid].at < at) {
      lo = mid + 1;
    } else {
      hi = mid;
    }
  }
  return lo;
}

/** The samples in `span`. */
export function within(samples: VitalsSample[], span: Span): VitalsSample[] {
  return samples.slice(firstFrom(samples, span.from), firstFrom(samples, span.to + 1));
}

/**
 * `read` over `span` in at most `columns` columns, each its highest sample, so a short spike
 * survives a long range. One line per stretch without a hole.
 */
export function lines(samples: VitalsSample[], read: Read, span: Span, columns: number): Point[][] {
  const length = span.to - span.from;
  const width = length / columns;
  const out: Point[][] = [];
  let line: Point[] = [];
  let column = NaN;
  let before: VitalsSample | null = null;
  const point = (s: VitalsSample): Point => ({ x: (s.at - span.from) / length, value: read(s) });
  const end = () => {
    const last = before && point(before);
    if (last && line.at(-1)!.x < last.x) {
      line.push(last);
    }
  };
  for (const s of within(samples, span)) {
    if (before && s.at - before.at > GAP_MS) {
      end();
      line = [];
    }
    const p = point(s);
    // Counted from the epoch: a sample stays in its column while the span moves on.
    const own = Math.floor(s.at / width);
    if (!line.length) {
      out.push(line);
      line.push(p);
    } else if (own !== column) {
      line.push(p);
    } else if (p.value > line.at(-1)!.value) {
      line[line.length - 1] = p;
    }
    column = own;
    before = s;
  }
  end();
  return out;
}

export function peak(samples: VitalsSample[], read: Read): number {
  return samples.reduce((max, s) => Math.max(max, read(s)), 0);
}

/** The sample nearest to `at`, unless `at` falls in a hole. */
export function nearest(samples: VitalsSample[], at: number): VitalsSample | null {
  const i = firstFrom(samples, at);
  const [a, b] = [samples[i - 1], samples[i]];
  const close = !a || (b && b.at - at < at - a.at) ? b : a;
  return close && Math.abs(close.at - at) <= GAP_MS / 2 ? close : null;
}

/** The top of a speed chart, in bytes per second: 1, 2, 5, 10, 20, 50… MB/s. */
export function speedTop(bytesPerSec: number): number {
  const mb = Math.max(bytesPerSec / MB, 1);
  const power = 10 ** Math.floor(Math.log10(mb));
  return ([1, 2, 5].find((n) => n * power >= mb) ?? 10) * power * MB;
}

/** The top of the memory chart: the next 512 MB above `bytes` with some air. */
export function memoryTop(bytes: number): number {
  return Math.max(1, Math.ceil((bytes * 1.1) / MEMORY_STEP)) * MEMORY_STEP;
}

/** SVG points of `line` in a `w`×`h` box, `top` px of it left free. */
export function toPoints(line: Point[], w: number, h: number, max: number, top = 1): string {
  const at = ({ x, value }: Point) =>
    `${(x * w).toFixed(1)},${(h - 0.5 - (Math.min(max, Math.max(0, value)) / max) * (h - top - 1)).toFixed(1)}`;
  // A lone sample still needs two points to be drawn.
  return (line.length === 1 ? [line[0], line[0]] : line).map(at).join(" ");
}

/** "now", "40 s ago", "3 min 20 s ago". */
export function agoText(ms: number): string {
  const s = Math.round(ms / 1000);
  if (s <= 0) {
    return "now";
  }
  const min = Math.floor(s / 60);
  return `${min ? `${min} min${s % 60 ? " " : ""}` : ""}${s % 60 ? `${s % 60} s` : ""} ago`;
}
