import type { Overlap, OverlapFile, Risk } from "$lib/api";
import { fileName, plural } from "$lib/text";
import { age } from "$lib/time";

export const RISK_LABEL: Record<Risk, string> = {
  wontMerge: "won't merge",
  mayConflict: "may conflict",
  merges: "merges",
};

/** The overlap entry for a working-copy row: the file itself, or the asset a `.meta` belongs to. */
export function overlapFor(overlap: Overlap | null, path: string): OverlapFile | null {
  return overlapLookup(overlap)(path);
}

/** `overlapFor` for every row of a list: the radar's files indexed once by path. */
export function overlapLookup(overlap: Overlap | null): (path: string) => OverlapFile | null {
  const byPath = new Map(overlap?.files.map((f) => [f.path, f]));
  return (path) => byPath.get(path) ?? (path.endsWith(".meta") ? byPath.get(path.slice(0, -5)) : undefined) ?? null;
}

/** "JG" for "Jean Guy", "MD" for "MD", "M" for "max". */
export function initials(name: string): string {
  const words = name.trim().split(/[\s._-]+/).filter(Boolean);
  if (words.length === 1 && /^[A-Z]{2,3}$/.test(words[0])) {
    return words[0];
  }
  return words
    .slice(0, 2)
    .map((w) => w[0].toUpperCase())
    .join("");
}

/** One stable colour per author, from the palette the R11 round used. */
const PEOPLE = ["#7fd9a6", "#56b4e9", "#f2c46a", "#ff9d80", "#cdb4ff", "#e8b84a", "#8b95a5"];
export function personColor(name: string): string {
  let h = 0;
  for (const c of name) {
    h = (h * 31 + c.charCodeAt(0)) >>> 0;
  }
  return PEOPLE[h % PEOPLE.length];
}

/** Key of one heads-up: a file and the newest origin commit that changed it. */
export const headsUpKey = (f: OverlapFile) => `${f.path}@${f.newestCommit}`;

/** "40 min ago", "just now". */
export function ago(seconds: number, now = Date.now() / 1000): string {
  const a = age(seconds, now);
  return a === "now" ? "just now" : /\d (min|h)$/.test(a) ? `${a} ago` : `on ${a}`;
}

export function headline(f: OverlapFile, now = Date.now() / 1000): string {
  return `${fileName(f.path)} changed on ${f.on} ${ago(f.newest, now)}`;
}

/** Why it matters and what to do, for the toast and the notification. */
export function advice(f: OverlapFile): string {
  const by = f.authors.join(", ");
  if (f.trunk) {
    return `Changed by ${by} on ${f.on}; also ${f.dirty ? "modified in the working copy" : "changed in a local commit"}. Can't be merged as text: merge ${f.on}.`;
  }
  return f.dirty
    ? `Changed by ${by}; also modified in the working copy. Can't be merged as text: commit, then pull.`
    : `Changed by ${by}; also changed in an unpushed commit. Can't be merged as text: pull to resolve.`;
}

/** The status lane's reminder: "2 modified files also changed on origin/feature, 1 on origin/main". */
export function laneLine(files: OverlapFile[]): string {
  const counts = new Map<string, number>();
  for (const f of files) {
    counts.set(f.on, (counts.get(f.on) ?? 0) + 1);
  }
  return [...counts]
    .map(([on, n], i) => (i ? `${n} on ${on}` : `${plural(n, "modified file")} also changed on ${on}`))
    .join(", ");
}

/** The strip's count per remote branch (upstream first), worst risk first in each. */
export function stripLabel(overlap: Overlap | null): { parts: { what: string; on: string }[]; risk: Risk } | null {
  const files = overlap?.files ?? [];
  if (!files.length) {
    return null;
  }
  const many = (k: number) => (k === 1 ? "file" : "files");
  const parts = (overlap?.against ?? []).flatMap((on) => {
    const mine = files.filter((f) => f.on === on);
    const wont = mine.filter((f) => f.risk === "wontMerge").length;
    if (!mine.length) {
      return [];
    }
    return wont
      ? [{ what: `${wont} ${many(wont)} won't merge`, on: ` with ${on}` }]
      : [{ what: `${mine.length} ${many(mine.length)} also changed`, on: ` on ${on}` }];
  });
  return { parts, risk: files[0].risk };
}
