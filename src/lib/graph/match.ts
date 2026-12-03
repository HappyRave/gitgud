/** `text` cut around the first case-insensitive occurrence of `query`; `mark` is empty when there is none. */
export function splitMatch(text: string, query: string): { before: string; mark: string; after: string } {
  const q = query.trim().toLowerCase();
  const at = q ? text.toLowerCase().indexOf(q) : -1;
  if (at < 0) {
    return { before: text, mark: "", after: "" };
  }
  return { before: text.slice(0, at), mark: text.slice(at, at + q.length), after: text.slice(at + q.length) };
}

/** A path cut into its folder part (`dir`) and the first match of `query` (`mark`), which may span both. */
export function pathParts(path: string, query: string | null): { text: string; dir: boolean; mark: boolean }[] {
  const cut = path.lastIndexOf("/") + 1;
  const m = splitMatch(path, query ?? "");
  const start = m.before.length;
  const end = start + m.mark.length;
  const bounds = [...new Set([0, cut, start, end, path.length])].sort((a, b) => a - b);
  const parts: { text: string; dir: boolean; mark: boolean }[] = [];
  for (let i = 0; i + 1 < bounds.length; i++) {
    const [a, b] = [bounds[i], bounds[i + 1]];
    if (a < b) {
      parts.push({ text: path.slice(a, b), dir: a < cut, mark: a >= start && b <= end && start < end });
    }
  }
  return parts;
}
