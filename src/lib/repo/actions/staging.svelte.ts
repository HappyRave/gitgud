import { SvelteMap, SvelteSet } from "svelte/reactivity";
import {
  discard,
  discardHunk,
  discardLines,
  hunkHeader,
  stage,
  stageHunk,
  stageLines,
  takeVersion,
  unstage,
  unstageHunk,
  unstageLines,
  type Hunk,
  type LineSelect,
  type Opened,
} from "$lib/api";
import { stageable } from "$lib/changes/working";
import type { RepoActionsDeps } from "../actions.svelte";

const PART_LABEL = { stage: "Staging", unstage: "Unstaging", discard: "Discarding" } as const;

/** A file's stage or unstage on its way. */
export interface Pending {
  staged: boolean;
}

/** How long a landed mark's settle animation (`land` in StatusList) runs. */
export const LANDED_MS = 260;

const fileCountLabel = (paths: string[]) => (paths.length === 1 ? paths[0] : `${paths.length} files`);

export function createStagingActions(
  deps: RepoActionsDeps,
  write: (run: (id: number) => Promise<Opened>, done: string | undefined, label: string) => Promise<boolean>,
  writeStatus: (run: (id: number) => Promise<Opened>, done: string | undefined, label: string) => Promise<boolean>,
) {
  /** Files with a stage or unstage queued or running, by path: whether each ends up staged. A later
   *  click on the same file replaces its entry, and only the write that set an entry clears it. */
  const pending = new SvelteMap<string, Pending>();
  /** Files whose stage or unstage just landed, for `LANDED_MS`: their marks settle in. */
  const landed = new SvelteSet<string>();

  function indexWrite(paths: string[], staged: boolean, run: (id: number) => Promise<Opened>, label: string) {
    const mine: Pending = { staged };
    for (const p of paths) {
      pending.set(p, mine);
    }
    void writeStatus(run, undefined, label).then((ok) => {
      const done = paths.filter((p) => pending.get(p) === mine);
      for (const p of done) {
        pending.delete(p);
      }
      if (ok) {
        for (const p of done) {
          landed.add(p);
        }
        setTimeout(() => done.forEach((p) => landed.delete(p)), LANDED_MS);
      }
    });
  }

  const stagePaths = (paths: string[]) => {
    indexWrite(paths, true, (id) => stage(id, paths), `Staging ${fileCountLabel(paths)}…`);
  };

  return {
    pending,
    landed,
    stage: stagePaths,
    unstage: (paths: string[]) => {
      indexWrite(paths, false, (id) => unstage(id, paths), `Unstaging ${fileCountLabel(paths)}…`);
    },
    stageEverything: () => {
      // Staging a conflicted file would mark it resolved.
      const entries = (deps.session.status?.entries ?? []).filter((e) => e.kind !== "conflicted");
      stagePaths(stageable(entries, entries.map((e) => e.path), pending));
    },
    discard: (paths: string[]) => {
      void writeStatus((id) => discard(id, paths), undefined, `Discarding ${fileCountLabel(paths)}…`);
    },
    hunk: (filePath: string, action: "stage" | "unstage" | "discard", h: Hunk) => {
      const header = hunkHeader(h);
      const run = { stage: stageHunk, unstage: unstageHunk, discard: discardHunk }[action];
      void writeStatus((id) => run(id, filePath, header), undefined, `${PART_LABEL[action]} hunk…`);
    },
    lines: (filePath: string, action: "stage" | "unstage" | "discard", select: LineSelect) => {
      const run = { stage: stageLines, unstage: unstageLines, discard: discardLines }[action];
      void writeStatus((id) => run(id, filePath, select), undefined, `${PART_LABEL[action]} lines…`);
    },
    /** `label` is what the user picked; `commit` is what it was when compared. */
    takeFromCompare: (commit: string, label: string, path: string) => {
      void write((id) => takeVersion(id, commit, path), `Took ${path} from ${label} · Ctrl+Z undoes it`, `Taking ${path} from ${label}…`);
    },
  };
}
