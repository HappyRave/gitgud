import type { MetaIssue, OverlapFile, Reversion, StashEntry } from "$lib/api";
import type { IconName } from "$lib/icons";
import { laneLine } from "$lib/overlap/radar";
import { fileName, plural } from "$lib/text";

export interface LaneAction {
  label: string;
  run: () => void;
  primary?: boolean;
  disabled?: boolean;
}

/** A line of the working copy's status lane. */
export interface LaneNotice {
  id: string;
  /** Its accessible name, when tests or screen readers need one. */
  label?: string;
  strong?: string;
  text: string;
  actions?: LaneAction[];
  /** A reminder, not a call: no tint, its action a link. */
  quiet?: boolean;
  /** A quiet notice's mark, a warning when not given. */
  icon?: IconName;
}

export interface LaneFacts {
  /** Older versions the staged files go back to. */
  reversions: Reversion[];
  /** Overlaps git may not merge by itself. */
  risky: OverlapFile[];
  pullAfterCommit: boolean;
  /** The selected LFS file, when a lock would keep others off it. */
  lockable: string | null;
  metaIssues: MetaIssue[];
  /** What "Stash and switch" left on this branch. */
  left: { stash: StashEntry; to: string } | null;
  busy: boolean;
}

export interface LaneCalls {
  showReversions: (paths: string[], commit: string) => void;
  lock: (path: string) => void;
  showOverlap: () => void;
  showStash: (stash: StashEntry) => void;
  popStash: (stash: StashEntry) => void;
}

/** What the working copy has to say, most urgent first: the lane shows the first. */
export function laneNotices(facts: LaneFacts, calls: LaneCalls): LaneNotice[] {
  const { reversions, risky, pullAfterCommit, lockable, metaIssues, left, busy } = facts;
  const out: LaneNotice[] = [];
  if (reversions.length) {
    const [{ commit, author, subject }, ...others] = reversions;
    const paths = reversions.flatMap((r) => r.paths);
    const files = paths.length === 1 ? `${fileName(paths[0])} undoes` : `${paths.length} staged files undo`;
    out.push({
      id: "reversions",
      label: "Going back to an older version",
      strong: "Older version",
      text: `${files} ${author}'s "${subject}"${others.length ? ` and ${plural(others.length, "more commit")}` : ""}`,
      actions: [{ label: "Show", run: () => calls.showReversions(paths, commit) }],
    });
  }
  const pulled = risky.filter((f) => !f.trunk);
  if (pullAfterCommit && pulled.length) {
    out.push({
      id: "pull",
      strong: "Pulls after this commit",
      text: `to merge ${pulled.length === 1 ? fileName(pulled[0].path) : `${pulled.length} files`} with ${pulled[0].on}.`,
    });
  }
  if (lockable) {
    out.push({
      id: "lock",
      text: "This LFS asset isn't locked yet.",
      actions: [{ label: "Lock file", run: () => calls.lock(lockable), disabled: busy }],
    });
  }
  for (const issue of metaIssues) {
    out.push({ id: `meta:${issue.kind}:${issue.path}`, strong: ".meta", text: issue.detail });
  }
  if (risky.length && !pullAfterCommit) {
    out.push({
      id: "overlap",
      label: "Also changed on the remote",
      text: laneLine(risky),
      quiet: true,
      actions: [{ label: "Show", run: calls.showOverlap }],
    });
  }
  if (left) {
    const { stash } = left;
    out.push({
      id: "left",
      text: `Stashed here before switching to ${left.to}`,
      quiet: true,
      icon: "stash",
      actions: [
        { label: "Show", run: () => calls.showStash(stash) },
        { label: "Pop", run: () => calls.popStash(stash), disabled: busy },
      ],
    });
  }
  return out;
}

/** The reversions still staged: one goes once its files have left the index. */
export function stagedReversions(reversions: Reversion[], staged: ReadonlySet<string>): Reversion[] {
  return reversions
    .map((r) => ({ ...r, paths: r.paths.filter((p) => staged.has(p)) }))
    .filter((r) => r.paths.length > 0);
}
