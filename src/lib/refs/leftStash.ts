import type { StashEntry } from "$lib/api";

/** How `Session::stash_and_checkout` names its stashes. */
const LEFT_FOR = "before switching to ";

/** The newest stash "Stash and switch" made on `branch`, and where it was switching to. */
export function leftStash(stashes: StashEntry[], branch: string): { index: number; to: string } | null {
  const left = stashes.find((s) => s.branch === branch && s.message.startsWith(LEFT_FOR));
  return left ? { index: left.index, to: left.message.slice(LEFT_FOR.length) } : null;
}
