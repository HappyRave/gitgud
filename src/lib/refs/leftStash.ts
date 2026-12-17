import type { StashEntry } from "$lib/api";

/** The newest stash "Stash and switch" made on `branch`, and where it was switching to. */
export function leftStash(stashes: StashEntry[], branch: string): { index: number; to: string } | null {
  const left = stashes.find((s) => s.branch === branch && s.leftFor);
  return left?.leftFor ? { index: left.index, to: left.leftFor } : null;
}
