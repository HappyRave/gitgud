/** What a file is, for the `is:` words. */
export interface FileFacts {
  isNew: boolean;
  isDeleted: boolean;
  isModified: boolean;
  isLfs: boolean;
  eolOnly: boolean;
}

/** The filter field's text, read once: plain words match the path, `*` / `?` make a pattern, `ext:` / `is:` / `dir:` narrow. */
export interface FilterQuery {
  words: string[];
  globs: RegExp[];
  ext: string[];
  is: string[];
  dir: string[];
}

export const IS_WORDS = ["new", "mod", "del", "lfs", "eol"] as const;

export function parseFilter(text: string): FilterQuery {
  const q: FilterQuery = { words: [], globs: [], ext: [], is: [], dir: [] };
  for (const raw of text.trim().split(/\s+/)) {
    if (!raw) {
      continue;
    }
    const w = raw.toLowerCase();
    const m = /^(ext|is|dir):(.*)$/.exec(w);
    if (m) {
      const value = m[2].replace(/^\./, "").replace(/\/$/, "");
      if (value) {
        q[m[1] as "ext" | "is" | "dir"].push(value);
      }
    } else if (/[*?]/.test(w)) {
      q.globs.push(globRe(w));
    } else {
      q.words.push(w);
    }
  }
  return q;
}

function globRe(glob: string): RegExp {
  const body = glob.replace(/[.+^${}()|[\]\\]/g, "\\$&").replace(/\*/g, ".*").replace(/\?/g, ".");
  return new RegExp(`^${body}$`);
}

export function isEmptyQuery(q: FilterQuery): boolean {
  return !q.words.length && !q.globs.length && !q.ext.length && !q.is.length && !q.dir.length;
}

/** The file type a path counts as: the text after its name's last dot, lower case ("" without one). */
export function extOf(path: string): string {
  const name = path.slice(path.lastIndexOf("/") + 1);
  const dot = name.lastIndexOf(".");
  return dot <= 0 ? "" : name.slice(dot + 1).toLowerCase();
}

/** Whether `path` passes the query and, when some are picked, is one of the `exts` chips. */
export function matchesFilter(path: string, q: FilterQuery, exts: ReadonlySet<string>, facts: () => FileFacts): boolean {
  const lower = path.toLowerCase();
  const ext = extOf(lower);
  if (exts.size && !exts.has(ext)) {
    return false;
  }
  if (q.ext.length && !q.ext.includes(ext)) {
    return false;
  }
  for (const w of q.words) {
    if (!lower.includes(w)) {
      return false;
    }
  }
  if (q.globs.length) {
    const name = lower.slice(lower.lastIndexOf("/") + 1);
    if (!q.globs.every((re) => re.test(lower) || re.test(name))) {
      return false;
    }
  }
  if (q.dir.length && !q.dir.some((d) => lower.startsWith(`${d}/`) || lower.includes(`/${d}/`))) {
    return false;
  }
  if (q.is.length) {
    const f = facts();
    const has: Record<string, boolean> = { new: f.isNew, mod: f.isModified, del: f.isDeleted, lfs: f.isLfs, eol: f.eolOnly };
    if (!q.is.every((w) => has[w] ?? false)) {
      return false;
    }
  }
  return true;
}

/** File types and how many paths have each, most first (ties by name). */
export function extCounts(paths: Iterable<string>): [string, number][] {
  const counts = new Map<string, number>();
  for (const p of paths) {
    const e = extOf(p);
    counts.set(e, (counts.get(e) ?? 0) + 1);
  }
  return [...counts].sort((a, b) => b[1] - a[1] || (a[0] < b[0] ? -1 : 1));
}

/** `text` cut into plain and matching runs (case-insensitive), for drawing marks. */
export function markRuns(text: string, words: readonly string[]): { text: string; hit: boolean }[] {
  if (!words.length) {
    return [{ text, hit: false }];
  }
  const lower = text.toLowerCase();
  const runs: { text: string; hit: boolean }[] = [];
  let plain = "";
  for (let i = 0; i < text.length; ) {
    const w = words.find((word) => word && lower.startsWith(word, i));
    if (w) {
      if (plain) {
        runs.push({ text: plain, hit: false });
        plain = "";
      }
      runs.push({ text: text.slice(i, i + w.length), hit: true });
      i += w.length;
    } else {
      plain += text[i];
      i++;
    }
  }
  if (plain) {
    runs.push({ text: plain, hit: false });
  }
  return runs;
}
