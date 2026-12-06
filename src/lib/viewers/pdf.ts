export type PageState = "same" | "changed" | "added" | "removed";

export interface PageMatch {
  /** 0-based page in the earlier version, or null for an added page. */
  before: number | null;
  after: number | null;
  state: PageState;
  /** Neither page has text (a scan), so it was paired by position, not compared. */
  noText: boolean;
}

const norm = (s: string) => s.replace(/\s+/g, " ").trim();

/**
 * Lines pages up by their text, so an inserted page doesn't make every later page
 * "changed": equal texts anchor, pages between anchors pair up in order as changed,
 * the rest are added or removed. Pages without text never anchor.
 */
export function matchPages(before: string[], after: string[]): PageMatch[] {
  // Texts as numbers (0: no text): the n × m comparisons below then cost nothing per page length.
  const ids = new Map<string, number>([["", 0]]);
  const intern = (s: string) => {
    const t = norm(s);
    let id = ids.get(t);
    if (id === undefined) {
      id = ids.size;
      ids.set(t, id);
    }
    return id;
  };
  const b = before.map(intern);
  const a = after.map(intern);
  const n = b.length;
  const m = a.length;
  let prefix = 0;
  while (prefix < n && prefix < m && b[prefix] !== 0 && b[prefix] === a[prefix]) {
    prefix++;
  }
  let suffix = 0;
  while (n - 1 - suffix > prefix && m - 1 - suffix > prefix && b[n - 1 - suffix] !== 0 && b[n - 1 - suffix] === a[m - 1 - suffix]) {
    suffix++;
  }
  const midB = b.slice(prefix, n - suffix);
  const midA = a.slice(prefix, m - suffix);
  const mn = midB.length;
  const mm = midA.length;
  const out: PageMatch[] = [];
  for (let p = 0; p < prefix; p++) {
    out.push({ before: p, after: p, state: "same", noText: false });
  }
  const gap = (bs: number[], as: number[]) => {
    const k = Math.min(bs.length, as.length);
    for (let x = 0; x < k; x++) {
      out.push({ before: bs[x], after: as[x], state: "changed", noText: b[bs[x]] === 0 && a[as[x]] === 0 });
    }
    for (const i of bs.slice(k)) {
      out.push({ before: i, after: null, state: "removed", noText: false });
    }
    for (const j of as.slice(k)) {
      out.push({ before: null, after: j, state: "added", noText: false });
    }
  };
  if (mn > 0 || mm > 0) {
    if (mn * mm > 250_000) {
      gap(
        midB.map((_, i) => prefix + i),
        midA.map((_, j) => prefix + j),
      );
    } else {
      const lcs = Array.from({ length: mn + 1 }, () => new Uint32Array(mm + 1));
      for (let i = mn - 1; i >= 0; i--) {
        for (let j = mm - 1; j >= 0; j--) {
          lcs[i][j] = midB[i] !== 0 && midB[i] === midA[j] ? lcs[i + 1][j + 1] + 1 : Math.max(lcs[i + 1][j], lcs[i][j + 1]);
        }
      }
      let i = 0;
      let j = 0;
      let bs: number[] = [];
      let as: number[] = [];
      while (i < mn || j < mm) {
        if (i < mn && j < mm && midB[i] !== 0 && midB[i] === midA[j] && lcs[i][j] === lcs[i + 1][j + 1] + 1) {
          gap(bs, as);
          bs = [];
          as = [];
          out.push({ before: prefix + i, after: prefix + j, state: "same", noText: false });
          i++;
          j++;
        } else if (j < mm && (i >= mn || lcs[i][j + 1] >= lcs[i + 1][j])) {
          as.push(prefix + j++);
        } else {
          bs.push(prefix + i++);
        }
      }
      gap(bs, as);
    }
  }
  for (let s = 0; s < suffix; s++) {
    out.push({ before: n - suffix + s, after: m - suffix + s, state: "same", noText: false });
  }
  return out;
}

/**
 * Text runs of one page that the other page doesn't have (as a multiset), by
 * index, for highlighting what changed.
 */
export function changedRuns(mine: string[], theirs: string[]): Set<number> {
  const pool = new Map<string, number>();
  for (const s of theirs) {
    const k = norm(s);
    pool.set(k, (pool.get(k) ?? 0) + 1);
  }
  const out = new Set<number>();
  mine.forEach((s, i) => {
    const k = norm(s);
    if (k === "") {
      return;
    }
    const left = pool.get(k) ?? 0;
    if (left > 0) {
      pool.set(k, left - 1);
    } else {
      out.add(i);
    }
  });
  return out;
}

/** "3", or "7–8" when a page moved: the after page, else the before page. */
export function pageLabel(p: PageMatch): string {
  if (p.after === null) {
    return `${(p.before ?? 0) + 1}`;
  }
  if (p.before !== null && p.before !== p.after) {
    return `${p.before + 1}→${p.after + 1}`;
  }
  return `${p.after + 1}`;
}

/** "12 pages · 2 changed · 1 added (p.5) · pages matched by their text". */
export function pdfCaption(pages: PageMatch[], afterCount: number, compare: boolean): string[] {
  const out = [`${afterCount} ${afterCount === 1 ? "page" : "pages"}`];
  if (!compare) {
    return out;
  }
  const list = (s: PageState, side: "before" | "after") => {
    const ps = pages.filter((p) => p.state === s && !p.noText).map((p) => (p[side] ?? 0) + 1);
    return ps.length ? `${ps.length} ${s} (p.${ps.slice(0, 4).join(", ")}${ps.length > 4 ? "…" : ""})` : null;
  };
  const parts = [list("changed", "after"), list("added", "after"), list("removed", "before")].filter((x): x is string => !!x);
  out.push(...(parts.length ? parts : ["no page changed"]));
  const scans = pages.filter((p) => p.noText).length;
  if (scans) {
    out.push(`${scans} ${scans === 1 ? "page has" : "pages have"} no text and ${scans === 1 ? "is" : "are"} paired by position`);
  }
  out.push("pages matched by their text");
  return out;
}
