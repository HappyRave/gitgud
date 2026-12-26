/** How well `needle` fits `text`: words found whole beat letters found in order; null when it doesn't fit. */
export function fuzzyScore(text: string, needle: string): number | null {
  const q = needle.trim().toLowerCase();
  if (!q) {
    return 0;
  }
  const hay = text.toLowerCase();
  const direct = hay.indexOf(q);
  if (direct >= 0) {
    return direct === 0 ? 100 : 80 - direct * 0.1;
  }
  let found = 0;
  let score = 0;
  for (let i = 0; i < hay.length && found < q.length; i++) {
    if (hay[i] === q[found]) {
      score += i === 0 || hay[i - 1] === " " ? 5 : 2;
      found++;
    }
  }
  return found === q.length ? score : null;
}

/** The items that `score` finds a fit for, best first. */
export function bestMatches<T>(items: readonly T[], score: (item: T) => number | null): T[] {
  return items
    .flatMap((item) => {
      const s = score(item);
      return s === null ? [] : [{ item, s }];
    })
    .sort((a, b) => b.s - a.s)
    .map(({ item }) => item);
}
