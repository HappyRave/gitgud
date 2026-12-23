import type { StashEntry } from "$lib/api";

export type ProposalFocus = "approve" | "changes";

/** A stash: its commit, and where the list showed it. */
export type StashRef = Pick<StashEntry, "id" | "index">;

/** What the inspector shows instead of the working copy. */
export type Detail =
  | { kind: "commit"; id: string }
  | ({ kind: "stash" } & StashRef)
  | { kind: "proposal"; id: string; focus?: ProposalFocus }
  /** A file's history or blame; Close goes back to the commit it was opened from, if any. */
  | { kind: "file"; path: string; mode: "history" | "blame"; rev: string | null; from: string | null };

/** The commit the inspector is about: the one shown, or the one a file's history was opened from. */
export function detailCommit(detail: Detail | null): string | null {
  return detail?.kind === "commit" ? detail.id : detail?.kind === "file" ? detail.from : null;
}
