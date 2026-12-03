/**
 * Where find hits sit on the scrollbar: the top pixel of a `markH`-tall tick per hit, in
 * `0..track - markH`, rows spread over the whole track, hits that land on the same pixel kept once.
 */
export function scrollMarks(rows: Iterable<number>, rowCount: number, track: number, markH: number): number[] {
  if (rowCount <= 0 || track <= markH) {
    return [];
  }
  const span = track - markH;
  const ys = new Set<number>();
  for (const row of rows) {
    ys.add(Math.round((row / Math.max(1, rowCount - 1)) * span));
  }
  return [...ys].sort((a, b) => a - b);
}
