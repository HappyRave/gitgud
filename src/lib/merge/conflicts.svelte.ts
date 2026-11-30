import { SvelteMap } from "svelte/reactivity";
import {
  mergeAbort,
  mergeCommit,
  rebaseStep,
  resolvePropertyMerge,
  resolveSide,
  resolveWith,
  sequencerStep,
  unityConfirmVerify,
  unityRemergeConflicts,
  type MergeSide,
  type MergeState,
  type Opened,
  type RebaseStep,
  type RepoState,
  type RowPick,
  type SequencerStep,
} from "$lib/api";
import type { RepoSession } from "$lib/repo/session.svelte";
import { mergeMessage } from "./resolve";

/**
 * A stopped merge, rebase step or cherry-pick / revert as the conflict view shows it: how each
 * file was resolved, the commit message, and the steps that resolve and finish it.
 */
export class Conflicts {
  /** How each resolved file was resolved, for the merge message's summary. */
  readonly how = new SvelteMap<string, string>();
  /** The message as the user edited it; `null` keeps the generated one. */
  messageEdit = $state<string | null>(null);
  #session: RepoSession;

  /** What the conflict view shows; set while anything is stopped on conflicts. */
  readonly view = $derived.by<MergeState | null>(() => {
    const { merging, rebasing, sequencer } = this.#session;
    if (merging) {
      return merging;
    }
    if (rebasing && !rebasing.editing) {
      return { theirs: rebasing.subject ? `"${rebasing.subject}"` : "this commit", message: "", conflicts: rebasing.conflicts };
    }
    return sequencer ? { theirs: sequencer.shortId, message: sequencer.message, conflicts: sequencer.conflicts } : null;
  });
  readonly draft = $derived.by(() => {
    const merging = this.#session.merging;
    return merging ? (this.messageEdit ?? mergeMessage(merging.message, merging.conflicts, this.how)) : "";
  });
  /** Merge conflicts still unresolved. */
  readonly left = $derived.by(() => this.#session.merging?.conflicts.filter((c) => !c.resolved).length ?? 0);
  /** Unity property checks not yet confirmed. */
  readonly unconfirmed = $derived.by(
    () => this.#session.merging?.unityVerify?.reduce((n, f) => n + f.verify.filter((v) => !v.confirmed).length, 0) ?? 0,
  );

  constructor(session: RepoSession) {
    this.#session = session;
  }

  /** Before a new state read is shown: a different stop (or repo) starts with fresh picks. */
  beforeShow(next: Opened, state: RepoState) {
    const s = this.#session;
    const sameRebaseStep = !!state.rebase && state.rebase.step === s.rebasing?.step;
    const sameSequencer = !!state.sequencer && state.sequencer.commit === s.sequencer?.commit;
    if ((!state.merge && !sameRebaseStep && !sameSequencer) || next.id !== s.opened?.id) {
      this.how.clear();
      this.messageEdit = null;
    }
    if (state.merge?.conflicts.some((c) => !c.resolved)) {
      this.messageEdit = null;
    }
  }

  async #resolve(path: string, how: string, run: (id: number) => Promise<Opened>): Promise<boolean> {
    const before = this.how.get(path);
    this.how.set(path, how);
    const ok = await this.#session.write(run, undefined, `Resolving ${path}…`);
    if (!ok) {
      if (before === undefined) {
        this.how.delete(path);
      } else {
        this.how.set(path, before);
      }
    }
    return ok;
  }

  resolveText = (path: string, content: string, how: string) => this.#resolve(path, how, (id) => resolveWith(id, path, content, how));

  resolvePick = (path: string, side: MergeSide) =>
    this.#resolve(path, side === "yours" ? "keep yours" : "take theirs", (id) => resolveSide(id, path, side));

  resolveUnity = (path: string, picks: RowPick[]) =>
    this.#resolve(path, "merged by property", (id) => resolvePropertyMerge(id, path, picks));

  /** Commits the merge once every file is resolved and checked and the message isn't empty. */
  commit = () => {
    const message = this.draft;
    if (this.left === 0 && this.unconfirmed === 0 && message.trim()) {
      this.#session.write((id) => mergeCommit(id, message), "Merge committed · Ctrl+Z undoes it", "Committing merge…");
    }
  };

  abortMerge = () => this.#session.write((id) => mergeAbort(id), "Merge aborted · Ctrl+Z brings it back", "Aborting merge…");

  stepRebase = async (step: RebaseStep) => {
    const done = { continue: "Rebase finished", skip: "Rebase finished", abort: "Rebase aborted · Ctrl+Z brings it back" }[step];
    const label = { continue: "Continuing rebase…", skip: "Skipping commit…", abort: "Aborting rebase…" }[step];
    if ((await this.#session.write((id) => rebaseStep(id, step), undefined, label)) && !this.#session.rebasing) {
      this.#session.notice = done;
    }
  };

  stepSequencer = async (step: SequencerStep) => {
    const verb = this.#session.sequencer?.kind === "revert" ? "Revert" : "Cherry-pick";
    const done = step === "continue" ? `${verb} finished · Ctrl+Z undoes it` : `${verb} aborted · Ctrl+Z brings it back`;
    const label = step === "continue" ? `Continuing ${verb.toLowerCase()}…` : `Aborting ${verb.toLowerCase()}…`;
    if ((await this.#session.write((id) => sequencerStep(id, step), undefined, label)) && !this.#session.sequencer) {
      this.#session.notice = done;
    }
  };

  remergeUnity = () =>
    this.#session.write((id) => unityRemergeConflicts(id), "Re-merged Unity files with UnityYAMLMerge", "Re-merging Unity files…");

  confirmVerify = (path: string, fileId: string | null, property: string | null, confirmed: boolean) =>
    this.#session.write((id) => unityConfirmVerify(id, path, fileId, property, confirmed), undefined, "Saving check…");
}
