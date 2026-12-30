const LETTER = /[\p{L}\p{N}]/u;

/** Where `text`'s words start: after anything but a letter or digit, and at a capital after a small letter. */
function startsWord(text: string, at: number): boolean {
  const before = text[at - 1];
  return !before || !LETTER.test(before) || (/\p{Ll}/u.test(before) && /\p{Lu}/u.test(text[at]));
}

/**
 * How well `needle` fits `text`: words found whole beat letters found in order; null when it doesn't fit.
 * Letters in order are the beginnings of words ("mb" is Merge Branch), never picked out of their middles.
 */
export function fuzzyScore(text: string, needle: string): number | null {
  const q = needle.trim().toLowerCase();
  if (!q) {
    return 0;
  }
  const direct = text.toLowerCase().indexOf(q);
  if (direct >= 0) {
    return direct === 0 ? 100 : 80 - direct * 0.1;
  }
  /** The best score of the letters so far, by where the last one was found. */
  let ends = new Map([[-1, 0]]);
  for (const letter of q.replace(/\s+/g, "")) {
    const next = new Map<number, number>();
    let best: number | undefined;
    for (let i = 0; i < text.length; i++) {
      const running = ends.get(i - 1);
      if (running !== undefined && (best === undefined || running > best)) {
        best = running;
      }
      if (text[i].toLowerCase() !== letter) {
        continue;
      }
      const start = startsWord(text, i);
      const from = start ? best : running;
      if (from !== undefined) {
        next.set(i, from + (start ? 5 : 2));
      }
    }
    ends = next;
  }
  return ends.size ? Math.max(...ends.values()) : null;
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
