import type { Branches } from "$lib/api";

export interface PickRow {
  /** "Local", "On origin". */
  group: string;
  /** Without its remote: `feature/login`. */
  label: string;
  /** Full ref name, as `branch_times` keys it. */
  ref: string;
  /** The remote-tracking branch (`origin/feature/login`), or `null` for a local one. */
  remote: string | null;
}

/**
 * The branches one can switch to: the local ones but the current, then each remote's that no
 * local branch tracks yet, those whose name holds every word of `query`. `total` counts them unfiltered.
 */
export function pickRows(branches: Branches, query: string): { rows: PickRow[]; total: number; words: string[] } {
  const tracked = new Set(branches.local.map((b) => b.upstream));
  const all: PickRow[] = [
    ...branches.local
      .filter((b) => !b.current)
      .map((b) => ({ group: "Local", label: b.name, ref: `refs/heads/${b.name}`, remote: null })),
    ...branches.remotes.flatMap((r) =>
      r.branches
        .filter((name) => !tracked.has(name))
        .map((name) => ({ group: `On ${r.name}`, label: name.slice(r.name.length + 1), ref: `refs/remotes/${name}`, remote: name })),
    ),
  ];
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  return { rows: all.filter((r) => words.every((w) => r.label.toLowerCase().includes(w))), total: all.length, words };
}
