const UNITS = ["B", "KB", "MB", "GB", "TB"];

/** "0 B", "640 KB", "812 MB", "1.3 GB": three significant digits at most, 1024-based. */
export function formatBytes(bytes: number): string {
  let v = bytes;
  let u = 0;
  while (v >= 1000 && u < UNITS.length - 1) {
    v /= 1024;
    u += 1;
  }
  const digits = u === 0 || v >= 10 ? 0 : 1;
  return `${v.toFixed(digits)} ${UNITS[u]}`;
}

/** "1 commit", "2 commits"; `many` for a plural that isn't `one` + "s". */
export function plural(n: number, one: string, many = `${one}s`): string {
  return `${n.toLocaleString("en-US")} ${n === 1 ? one : many}`;
}

/** "a", "a and b", "a, b and c". */
export function andList(items: string[]): string {
  return items.length < 2 ? items.join() : `${items.slice(0, -1).join(", ")} and ${items.at(-1)}`;
}

/** The last part of a path inside a repo. */
export const fileName = (path: string) => path.slice(path.lastIndexOf("/") + 1);

/** A repo's folder name, from its path. */
export function repoName(path: string): string {
  const parts = path.split(/[\\/]/).filter(Boolean);
  return parts[parts.length - 1] ?? path;
}

/**
 * Shortens `text` to `max` characters by cutting the middle, so both a branch's
 * folder and its ending stay readable (R1 state 5).
 */
export function middleTruncate(text: string, max: number, headRatio = 0.4): string {
  if (text.length <= max) {
    return text;
  }
  const keep = max - 1;
  const head = Math.ceil(keep * headRatio);
  return `${text.slice(0, head)}…${text.slice(text.length - (keep - head))}`;
}
