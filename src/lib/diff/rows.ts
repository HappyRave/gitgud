import type { DiffLine, Hunk } from "$lib/api";
import { splitRows, type SplitRow } from "./split";

/** One drawn row of a diff: a hunk's header, a unified line, or a side-by-side pair. */
export type DiffRow =
  | { kind: "hunk"; hunk: number }
  | { kind: "line"; hunk: number; index: number; line: DiffLine }
  | { kind: "pair"; hunk: number; pair: SplitRow };

/** Every row of `hunks` in drawing order, each hunk led by its header row. */
export function diffRows(hunks: Hunk[], split: boolean): DiffRow[] {
  const rows: DiffRow[] = [];
  hunks.forEach((hunk, h) => {
    rows.push({ kind: "hunk", hunk: h });
    if (split) {
      for (const pair of splitRows(hunk)) {
        rows.push({ kind: "pair", hunk: h, pair });
      }
    } else {
      hunk.lines.forEach((line, index) => rows.push({ kind: "line", hunk: h, index, line }));
    }
  });
  return rows;
}

/** `rows` cut into blocks of at most `size`, drawn (or left as a spacer) together. */
export function blocks<T>(rows: T[], size: number): T[][] {
  const out: T[][] = [];
  for (let i = 0; i < rows.length; i += size) {
    out.push(rows.slice(i, i + size));
  }
  return out;
}

/** The block holding hunk `h`'s header row. */
export function blockOfHunk(rows: DiffRow[], h: number, size: number): number {
  const at = rows.findIndex((r) => r.kind === "hunk" && r.hunk === h);
  return at < 0 ? -1 : Math.floor(at / size);
}
