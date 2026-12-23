import {
  createTag,
  ignorePath,
  resetRepo,
  stashFiles,
  stashSave,
  type Opened,
} from "$lib/api";
import type { LfsFollow } from "$lib/lfs/follow.svelte";
import type { Conflicts } from "$lib/merge/conflicts.svelte";
import type { OverlapWatch } from "$lib/overlap/watch.svelte";
import type { HistoryEdits } from "$lib/plan/edits.svelte";
import { plural } from "$lib/text";
import { createBranchingActions } from "./actions/branching.svelte";
import { createProposalActions } from "./actions/proposals.svelte";
import { createStagingActions, LANDED_MS, type Pending } from "./actions/staging.svelte";
import { createSyncActions } from "./actions/sync.svelte";
import type { DialogActions } from "./dialogs";
import type { RepoExtras } from "./extras.svelte";
import type { RepoNavigation } from "./navigation.svelte";
import type { RepoSession } from "./session.svelte";

export { LANDED_MS, type Pending };

export interface RepoActionsDeps {
  session: RepoSession;
  conflicts: Conflicts;
  extras: RepoExtras;
  edits: HistoryEdits;
  watch: OverlapWatch;
  follow: LfsFollow;
  nav: RepoNavigation;
}

export type RepoActions = ReturnType<typeof createRepoActions>;

/** What a repo tab does to the repo: each runs through the session's queue, with its notice. */
export function createRepoActions(deps: RepoActionsDeps) {
  const write = (run: (id: number) => Promise<Opened>, done: string | undefined, label: string): Promise<boolean> =>
    deps.session.write(run, done, label);
  const writeStatus = (run: (id: number) => Promise<Opened>, done: string | undefined, label: string): Promise<boolean> =>
    deps.session.writeStatus(run, done, label);

  const staging = createStagingActions(deps, write, writeStatus);
  const branching = createBranchingActions(deps, write);
  const sync = createSyncActions(deps, write);
  const proposals = createProposalActions(deps, write);

  const dialogActions: DialogActions = {
    merge: (a) => branching.startMerge(a.rev, a.label),
    rebase: (a) => branching.startRebase(a.onto),
    pull: (_, strategy, remember) => sync.startPull(strategy, remember),
    push: (_, opts) => sync.startPush(opts),
    branch: (a, name, checkoutNew) => branching.submitBranch(a, name, checkoutNew),
    deleteBranch: (a) => branching.confirmDeleteBranch(a),
    deleteRemoteTag: (a) => void branching.confirmDeleteRemoteTag(a),
    forceUnlock: (a) => void sync.unlock(a.path, true),
    reset: (a, mode) =>
      mode === "fastForward"
        ? branching.fastForwardTo(a.id, a.shortId)
        : write((id) => resetRepo(id, a.id, mode), `Reset (${mode}) to ${a.shortId} · Ctrl+Z undoes it`, `Resetting (${mode}) to ${a.shortId}…`),
    restoreFiles: (a) => sync.restoreFilesNow(a.entry),
    sequencer: (a) => branching.runSequencer(a),
    stash: ({ paths }, message, includeUntracked) =>
      paths
        ? write(
            (id) => stashFiles(id, message, paths),
            `Stashed ${paths.length === 1 ? paths[0] : plural(paths.length, "file")} · Ctrl+Z undoes it`,
            "Stashing…",
          )
        : write((id) => stashSave(id, message, includeUntracked), "Stashed changes · Ctrl+Z undoes it", "Stashing…"),
    ignore: ({ path }, scope) => write((id) => ignorePath(id, path, scope), "Added to .gitignore · Ctrl+Z undoes it", "Updating .gitignore…"),
    tag: (a, name, message) => write((id) => createTag(id, name, a.target, message), `Created tag ${name}`, `Creating tag ${name}…`),
  };

  return {
    ...staging,
    ...branching,
    ...sync,
    ...proposals,
    dialogActions,
    // A spread copies a getter's value once, so the reactive ones are declared again.
    get heldSwitch() {
      return branching.heldSwitch;
    },
    get pullAfterCommit() {
      return sync.pullAfterCommit;
    },
    set pullAfterCommit(v: boolean) {
      sync.pullAfterCommit = v;
    },
  };
}
