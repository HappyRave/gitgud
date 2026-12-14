import type { ComparePoint, Comparison } from "$lib/api";
import type { ImageAt } from "$lib/images";

export const WORKING_COPY: ComparePoint = { kind: "worktree" };
export const rev = (r: string): ComparePoint => ({ kind: "rev", rev: r });

export function pointLabel(p: ComparePoint): string {
  return p.kind === "worktree" ? "Working copy" : p.rev;
}

export function samePoint(a: ComparePoint, b: ComparePoint): boolean {
  return a.kind === b.kind && (a.kind === "worktree" || a.rev === (b as { rev: string }).rev);
}

/**
 * The two points file versions come from: A's side is the split point in "brings" mode. `a` and
 * `b` must be the points `c` compared, not ones picked since.
 */
export function fileSides(c: Comparison, a: ComparePoint, b: ComparePoint): { from: ComparePoint; to: ComparePoint } {
  return {
    from: a.kind === "worktree" ? WORKING_COPY : rev(c.from),
    to: b.kind === "worktree" ? WORKING_COPY : rev(c.b),
  };
}

/** The image / file protocol's version for a side. */
export function imageAt(p: ComparePoint): ImageAt {
  return p.kind === "worktree" ? { at: "worktree" } : { at: "commit", commit: p.rev };
}
