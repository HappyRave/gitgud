import { SvelteMap, SvelteSet } from "svelte/reactivity";
import {
  aiDraftCommitMessage,
  checkout,
  checkoutOption,
  checkoutOptions,
  checkoutRemote,
  cherryPick,
  commit,
  createBranch,
  createTag,
  deleteBranch,
  deleteRemoteBranch,
  deleteRemoteTag,
  deleteTag,
  discard,
  discardHunk,
  discardLines,
  fetchRemotes,
  hunkHeader,
  ignorePath,
  lfsFollowScene,
  lfsLock,
  lfsPartialUpdate,
  lfsUnlock,
  merge,
  opLogPrune,
  openExternalUrl,
  prUrl,
  proposalApprove,
  proposalReject,
  proposalRemove,
  proposalRequestChanges,
  proposeFromWorktree,
  pull,
  push,
  pushTag,
  rebase,
  redo,
  refreshLocks,
  renameBranch,
  repoRefsExtras,
  repoStatusExtras,
  resetRepo,
  restack,
  restoreFiles,
  restoreTo,
  revertCommit,
  setUpstream,
  stage,
  stageHunk,
  stageLines,
  stashAndCheckout,
  stashApply,
  stashDrop,
  stashFiles,
  stashPop,
  stashSave,
  takeVersion,
  undo,
  unityCheckOpenAssets,
  unitySetupAndRemerge,
  unstage,
  unstageHunk,
  unstageLines,
  writeCommitGraph,
  type CheckoutOption,
  type CommitOptions,
  type Hunk,
  type LineSelect,
  type Opened,
  type OpEntry,
  type PullStrategy,
  type ResetMode,
  type Row,
  type SceneShare,
  type WorktreeInfo,
} from "$lib/api";
import type { AskOf, DialogActions, PushOptions } from "$lib/components/RepoDialogs.svelte";
import type { Failure } from "$lib/failure";
import { checkoutLabel, checkoutTarget } from "$lib/graph/checkout";
import { followedNotice, type LfsFollow } from "$lib/lfs/follow.svelte";
import type { Conflicts } from "$lib/merge/conflicts.svelte";
import type { OverlapWatch } from "$lib/overlap/watch.svelte";
import type { HistoryEdits } from "$lib/plan/edits.svelte";
import { fileName, plural } from "$lib/text";
import { stageable } from "$lib/working";
import type { RepoExtras } from "./extras.svelte";
import type { RepoNavigation } from "./navigation.svelte";
import type { RepoSession } from "./session.svelte";

export interface RepoActionsDeps {
  session: RepoSession;
  conflicts: Conflicts;
  extras: RepoExtras;
  edits: HistoryEdits;
  watch: OverlapWatch;
  follow: LfsFollow;
  nav: RepoNavigation;
}

const PULLED_NOTICE = {
  upToDate: "Already up to date",
  fastForwarded: "Pulled (fast-forward) · Ctrl+Z undoes it",
  merged: "Pulled (merged) · Ctrl+Z undoes it",
  rebased: "Pulled (rebased) · Ctrl+Z undoes it",
  conflicts: "Pull stopped on conflicts",
} as const;

const PART_LABEL = { stage: "Staging", unstage: "Unstaging", discard: "Discarding" } as const;

/** A file's stage or unstage on its way. */
export interface Pending {
  staged: boolean;
}

/** How long a landed mark's settle animation (`land` in StatusList) runs. */
export const LANDED_MS = 260;

const fileCountLabel = (paths: string[]) => (paths.length === 1 ? paths[0] : `${paths.length} files`);

/** What a repo tab does to the repo: each runs through the session's queue, with its notice. */
export class RepoActions {
  pullAfterCommit = $state(false);
  private guardSeq = 0;
  private checkoutSeq = 0;

  constructor(private readonly deps: RepoActionsDeps) {}

  write = (run: (id: number) => Promise<Opened>, done: string | undefined, label: string): Promise<boolean> =>
    this.deps.session.write(run, done, label);

  writeStatus = (run: (id: number) => Promise<Opened>, done: string | undefined, label: string): Promise<boolean> =>
    this.deps.session.writeStatus(run, done, label);

  takeFromCompare = (rev: string, path: string) => {
    void this.write((id) => takeVersion(id, rev, path), `Took ${path} from ${rev} · Ctrl+Z undoes it`, `Taking ${path} from ${rev}…`);
  };

  private async guardAssets(label: string, range: string, run: () => void) {
    const { session } = this.deps;
    const opened = session.opened;
    // Always asked: Unity may have started since the Unity state was last read.
    if (!opened) {
      run();
      return;
    }
    const id = opened.id;
    const mine = ++this.guardSeq;
    try {
      const touches = await session.activity("Checking open Unity assets…", () => unityCheckOpenAssets(id, range));
      if (mine !== this.guardSeq || !session.current(id)) {
        return;
      }
      if (touches) {
        this.deps.nav.ask = { kind: "openAssets", label, run };
        return;
      }
    } catch (err) {
      if (mine !== this.guardSeq || !session.current(id)) {
        return;
      }
      console.error("check open Unity assets:", err);
    }
    run();
  }

  guardedCheckout = (branch: string) => {
    this.switchTo({ kind: "switch", branch }, (id) => checkout(id, branch));
  };

  /** The switch git refused over uncommitted edits, until another error or action replaces its banner. */
  #held = $state.raw<{ option: CheckoutOption; error: Failure } | null>(null);
  readonly heldSwitch = $derived.by(() => {
    const held = this.#held;
    if (!held || held.error !== this.deps.session.error || held.error.files.length === 0) {
      return null;
    }
    const { files, kind } = held.error;
    const first = fileName(files[0]);
    const rest = files.length > 1 ? ` and ${plural(files.length - 1, "other file")}` : "";
    return {
      title: `Can't switch to ${checkoutTarget(held.option).name} yet`,
      text: kind === "newFilesInTheWay" ? `it has its own ${first}${rest}, which would replace yours` : `your edits to ${first}${rest} would be overwritten`,
      actions: [
        {
          label: "Commit first",
          run: () => {
            this.deps.session.error = null;
            this.deps.nav.goToCommit();
          },
        },
        { label: "Stash and switch", primary: true, run: () => this.stashAndSwitch(held.option) },
      ],
    };
  });

  private switchTo(option: CheckoutOption, run: (id: number) => Promise<Opened>, done?: string) {
    const { name, rev } = checkoutTarget(option);
    void this.guardAssets(`Check out ${name}`, `HEAD..${rev}`, async () => {
      const ok = await this.write(run, done, `Checking out ${name}…`);
      const error = this.deps.session.error;
      this.#held = !ok && error ? { option, error } : null;
    });
  }

  private stashAndSwitch(option: CheckoutOption) {
    const { name } = checkoutTarget(option);
    void this.write((id) => stashAndCheckout(id, option), `Stashed your changes and switched to ${name} · Ctrl+Z undoes both`, `Checking out ${name}…`);
  }

  private runCheckout(option: CheckoutOption) {
    if (option.kind === "track" && option.taken) {
      this.deps.nav.ask = { kind: "branch", mode: "checkoutRemote", remoteBranch: option.remote };
      return;
    }
    this.switchTo(option, (id) => checkoutOption(id, option), `Checked out ${checkoutTarget(option).name} · Ctrl+Z undoes it`);
  }

  /** Switches to `local`, created to track `remote` (`origin/x`); asks for a name when there is a branch called so. */
  checkoutRemoteBranch = (remote: string, local: string) => {
    this.runCheckout({ kind: "track", remote, local, taken: !!this.deps.extras.localBranch(local) });
  };

  checkoutRow = async (row: Row, x: number, y: number) => {
    const { session, conflicts, nav } = this.deps;
    if (!session.opened || session.busy || conflicts.view) {
      return;
    }
    const id = session.opened.id;
    const mine = ++this.checkoutSeq;
    let options: CheckoutOption[];
    try {
      options = await session.activity("Loading checkout options…", () => checkoutOptions(id, row.id));
    } catch (err) {
      if (mine === this.checkoutSeq && session.current(id)) {
        session.reportError(err);
      }
      return;
    }
    if (mine !== this.checkoutSeq || !session.current(id) || session.busy || conflicts.view) {
      return;
    }
    if (options.length === 1) {
      this.runCheckout(options[0]);
    } else if (options.length > 1) {
      nav.checkoutMenu = { x, y, items: options.map((o) => ({ label: checkoutLabel(o), run: () => this.runCheckout(o) })) };
    }
  };

  refreshLocks = () => {
    const { session } = this.deps;
    if (session.id !== null) {
      refreshLocks(session.id).catch(session.reportError);
    }
  };

  lockFile = (filePath: string) => {
    return this.deps.session.call(`Locking ${filePath}…`, async (id) => {
      await lfsLock(id, filePath);
      return `Locked ${filePath}`;
    });
  };

  /** Unlocks a file of yours; `force` on someone else's asks first, naming them. */
  unlockFile = (filePath: string, force = false) => {
    if (force) {
      const owner = this.deps.extras.locks.find((l) => l.path === filePath)?.owner ?? "Someone";
      this.deps.nav.ask = { kind: "forceUnlock", path: filePath, owner };
      return;
    }
    void this.unlock(filePath, false);
  };

  private unlock = (filePath: string, force: boolean) => {
    return this.deps.session.call(`Unlocking ${filePath}…`, async (id) => {
      await lfsUnlock(id, filePath, force);
      return `Unlocked ${filePath}`;
    });
  };

  setupAndRemergeUnity = () => {
    const { session, extras } = this.deps;
    return session.task("Re-merging Unity files…", async (id) => {
      const { opened, unity } = await unitySetupAndRemerge(id);
      extras.unityState = unity;
      await session.present(opened);
      return "Configured Smart Merge and re-merged Unity files";
    });
  };

  stashWrite = (kind: "apply" | "pop" | "drop", idx: number) => {
    const run = { apply: stashApply, pop: stashPop, drop: stashDrop }[kind];
    const [doing, done] = { apply: ["Applying", "Applied"], pop: ["Popping", "Popped"], drop: ["Dropping", "Dropped"] }[kind];
    return this.write((id) => run(id, idx), `${done} stash@{${idx}} · Ctrl+Z undoes it`, `${doing} stash@{${idx}}…`);
  };

  stashApply = (idx: number) => this.stashWrite("apply", idx);
  stashPop = (idx: number) => this.stashWrite("pop", idx);
  stashDrop = (idx: number) => this.stashWrite("drop", idx);

  /** Files with a stage or unstage queued or running, by path: whether each ends up staged. A later
   *  click on the same file replaces its entry, and only the write that set an entry clears it. */
  readonly pending = new SvelteMap<string, Pending>();
  /** Files whose stage or unstage just landed, for `LANDED_MS`: their marks settle in. */
  readonly landed = new SvelteSet<string>();

  #indexWrite(paths: string[], staged: boolean, run: (id: number) => Promise<Opened>, label: string) {
    const mine: Pending = { staged };
    for (const p of paths) {
      this.pending.set(p, mine);
    }
    void this.writeStatus(run, undefined, label).then((ok) => {
      const done = paths.filter((p) => this.pending.get(p) === mine);
      for (const p of done) {
        this.pending.delete(p);
      }
      if (ok) {
        for (const p of done) {
          this.landed.add(p);
        }
        setTimeout(() => done.forEach((p) => this.landed.delete(p)), LANDED_MS);
      }
    });
  }

  stage = (paths: string[]) => {
    this.#indexWrite(paths, true, (id) => stage(id, paths), `Staging ${fileCountLabel(paths)}…`);
  };

  unstage = (paths: string[]) => {
    this.#indexWrite(paths, false, (id) => unstage(id, paths), `Unstaging ${fileCountLabel(paths)}…`);
  };

  discard = (paths: string[]) => {
    void this.writeStatus((id) => discard(id, paths), undefined, `Discarding ${fileCountLabel(paths)}…`);
  };

  hunk = (filePath: string, action: "stage" | "unstage" | "discard", h: Hunk) => {
    const header = hunkHeader(h);
    const run = { stage: stageHunk, unstage: unstageHunk, discard: discardHunk }[action];
    void this.writeStatus((id) => run(id, filePath, header), undefined, `${PART_LABEL[action]} hunk…`);
  };

  lines = (filePath: string, action: "stage" | "unstage" | "discard", select: LineSelect) => {
    const run = { stage: stageLines, unstage: unstageLines, discard: discardLines }[action];
    void this.writeStatus((id) => run(id, filePath, select), undefined, `${PART_LABEL[action]} lines…`);
  };

  revert = (kind: "undo" | "redo") => {
    const { session, edits } = this.deps;
    return session.task(kind === "undo" ? "Undoing…" : "Redoing…", async (id) => {
      const result = kind === "undo" ? await undo(id) : await redo(id);
      edits.done = null;
      await session.present(result.opened);
      return `${kind === "undo" ? "Undid" : "Redid"}: ${result.action}`;
    });
  };

  startFetch = (prune = false) => {
    const { session } = this.deps;
    return session.network("fetch", async (id) => {
      const next = await fetchRemotes(id, prune);
      if (!session.current(id)) {
        return null;
      }
      await session.presentRefs(next);
      return "Fetched";
    });
  };

  startPull = (strategy: PullStrategy, remember: boolean) => {
    const { session } = this.deps;
    return session.network("pull", async (id) => {
      const { opened: next, outcome, lfs: followed } = await pull(id, strategy, remember);
      if (!session.current(id)) {
        return null;
      }
      if (outcome.kind === "upToDate" || outcome.kind === "diverged") {
        await session.presentRefs(next);
      } else {
        session.progress(id, "pull", {
          phase: "Refreshing working copy",
          percent: 0,
          done: 0,
          total: 0,
          bytes: null,
          cancellable: false,
        });
        await session.present(next);
      }
      if (outcome.kind === "diverged") {
        this.deps.nav.ask = { kind: "pull", ahead: outcome.ahead, behind: outcome.behind, upstream: outcome.upstream };
        return null;
      }
      const lfsLine = followed ? followedNotice(followed) : null;
      return lfsLine ? `${PULLED_NOTICE[outcome.kind]} · ${lfsLine}` : PULLED_NOTICE[outcome.kind];
    });
  };

  pullAuto = () => {
    void this.startPull("auto", false);
  };

  startPush = (opts: PushOptions) => {
    const { session } = this.deps;
    return session.network("push", async (id) => {
      const { opened: next, stillLocked } = await push(
        id,
        opts.remote,
        opts.branch,
        opts.remoteBranch,
        opts.setUpstream,
        opts.forceWithLease,
        opts.unlockPaths,
      );
      if (!session.current(id)) {
        return null;
      }
      const { edits } = this.deps;
      if (edits.done?.branch === opts.branch) {
        edits.done = { ...edits.done, pushed: null };
      }
      await session.presentRefs(next);
      if (stillLocked.length > 0) {
        session.reportError(`Pushed, but failed to unlock LFS ${stillLocked.length === 1 ? "file" : "files"}: ${stillLocked.join(", ")}`);
      }
      const verb = opts.forceWithLease ? "Force-pushed" : "Pushed";
      return `${verb} ${opts.branch} to ${opts.remote}/${opts.remoteBranch}`;
    });
  };

  restoreToEntry = (entry: OpEntry) => {
    const { session } = this.deps;
    return session.task("Restoring…", async (id) => {
      const result = await restoreTo(id, entry.id);
      await session.present(result.opened);
      return `Restored to before: ${result.action}`;
    });
  };

  restoreEntryFiles = (entry: OpEntry) => {
    void this.write((id) => restoreFiles(id, entry.id), undefined, "Restoring files…");
  };

  startMerge = async (rev: string, label: string) => {
    const { session } = this.deps;
    const into = session.branchName;
    void this.guardAssets(`Merge ${label} into ${into}`, `HEAD...${rev}`, async () => {
      if ((await this.write((id) => merge(id, rev), undefined, `Merging ${label} into ${into}…`)) && !session.merging) {
        session.notice = `Merged ${label} into ${into}`;
      }
    });
  };

  setBranchUpstream = (branch: string, upstream: string | null) => {
    void this.write(
      (id) => setUpstream(id, branch, upstream),
      upstream ? `Tracking ${upstream}` : `Cleared upstream for ${branch}`,
      "Setting upstream…",
    );
  };

  startRebase = async (onto: string) => {
    const { session } = this.deps;
    const branch = session.branchName;
    void this.guardAssets(`Rebase ${branch} onto ${onto}`, `${onto}...HEAD`, async () => {
      if ((await this.write((id) => rebase(id, onto), undefined, `Rebasing ${branch} onto ${onto}…`)) && !session.rebasing) {
        session.notice = `Rebased ${branch} onto ${onto} · Ctrl+Z undoes it`;
      }
    });
  };

  submitBranch = (a: AskOf<"branch">, name: string, checkoutNew: boolean) => {
    if (a.mode === "create") {
      void this.write((id) => createBranch(id, name, a.at ?? null, checkoutNew), `Created ${name} · Ctrl+Z undoes it`, `Creating ${name}…`);
    } else if (a.mode === "rename" && a.currentName) {
      const from = a.currentName;
      void this.write((id) => renameBranch(id, from, name), `Renamed ${from} to ${name} · Ctrl+Z undoes it`, `Renaming ${from}…`);
    } else if (a.mode === "checkoutRemote" && a.remoteBranch) {
      const remoteBranch = a.remoteBranch;
      this.switchTo(
        { kind: "track", remote: remoteBranch, local: name, taken: false },
        (id) => checkoutRemote(id, remoteBranch, name),
        `Checked out ${name} · Ctrl+Z undoes it`,
      );
    }
  };

  deleteTag = (name: string) => this.write((id) => deleteTag(id, name), `Deleted tag ${name}`, `Deleting tag ${name}…`);

  pushTag = (remote: string, name: string) => {
    return this.deps.session.network("push", async (id) => {
      await pushTag(id, remote, name);
      return `Pushed tag ${name} to ${remote}`;
    });
  };

  private confirmDeleteRemoteTag = ({ remote, tag: name }: AskOf<"deleteRemoteTag">) => {
    return this.deps.session.network("push", async (id) => {
      await deleteRemoteTag(id, remote, name);
      return `Deleted tag ${name} on ${remote}`;
    });
  };

  pruneOpLog = () => {
    const { session, extras } = this.deps;
    return session.call("Pruning op log…", async (id) => {
      extras.opStats = await opLogPrune(id);
      extras.opLogBump++;
      return "Pruned old op-log entries";
    });
  };

  optimizeCommitGraph = () => {
    return this.deps.session.call("Writing commit-graph cache…", async (id) => {
      await writeCommitGraph(id);
      return "Commit-graph cache updated";
    });
  };

  stageEverything = () => {
    const entries = this.deps.session.status?.entries ?? [];
    this.stage(stageable(entries, entries.map((e) => e.path), this.pending));
  };

  approveProposal = async (proposalId: string, message: string, selectedPaths: string[]) => {
    const ok = await this.write(
      (id) => proposalApprove(id, proposalId, selectedPaths, message),
      "Proposal approved and committed · Ctrl+Z undoes it",
      "Committing proposal…",
    );
    if (ok) {
      this.deps.nav.detail = null;
    }
  };

  requestProposalChanges = (proposalId: string, comment: string) => {
    const { session, extras } = this.deps;
    return session.call("Requesting changes…", async (id) => {
      const updated = await proposalRequestChanges(id, proposalId, comment);
      extras.proposalList = extras.proposalList.map((p) => (p.id === updated.id ? updated : p));
      return "Requested changes on proposal";
    });
  };

  rejectProposals = async (proposalIds: string[]) => {
    const { session, extras, nav } = this.deps;
    const n = proposalIds.length;
    const id = session.opened?.id ?? null;
    const ok = await this.write(
      (repoId) => proposalReject(repoId, proposalIds),
      n === 1 ? "Proposal rejected" : `${n} proposals rejected`,
      n === 1 ? "Rejecting proposal…" : `Rejecting ${n} proposals…`,
    );
    if (!ok && id !== null && session.current(id)) {
      // The ones before a failure are rejected already.
      try {
        const res = await repoStatusExtras(id, false);
        if (session.current(id) && res.proposals) {
          extras.showInbox(res.proposals);
        } else if (res.proposalsError) {
          console.error("proposals refresh:", res.proposalsError);
        }
      } catch (err) {
        console.error("proposals refresh:", err);
      }
    } else if (ok && nav.detail?.kind === "proposal" && proposalIds.includes(nav.detail.id)) {
      nav.detail = null;
    }
  };

  removeUnreadableProposal = (proposalId: string) =>
    this.write((id) => proposalRemove(id, proposalId), "Unreadable proposal removed", "Removing proposal…");

  rejectSingleProposal = (proposalId: string) => {
    void this.rejectProposals([proposalId]);
  };

  runRestack = (topBranch: string, onto: string) => {
    return this.write(
      (id) => restack(id, topBranch, onto),
      `Restacked ${topBranch} onto ${onto} · Ctrl+Z undoes it`,
      `Restacking ${topBranch} onto ${onto}…`,
    );
  };

  openStackPr = (url: string) => {
    openExternalUrl(url).catch(this.deps.session.reportError);
  };

  draftCommitMessage = async (): Promise<string | null> => {
    const { session } = this.deps;
    if (!session.opened) {
      return null;
    }
    let drafted: string | null = null;
    await session.call("Drafting commit message…", async (id) => {
      drafted = await aiDraftCommitMessage(id);
    });
    return drafted;
  };

  proposeWorktree = (wt: WorktreeInfo) => {
    const { session, extras } = this.deps;
    return session.call(`Importing ${wt.branch ?? wt.path}…`, async (id) => {
      const created = await proposeFromWorktree(
        id,
        wt.path,
        `Worktree changes from ${wt.branch ?? "detached"}`,
        "Imported from linked agent worktree",
        "worktree",
      );
      extras.proposalList = [created, ...extras.proposalList.filter((p) => p.id !== created.id)];
      this.deps.nav.showProposal(created.id);
      // The proposal is made; a failed re-read is told and the old list stays.
      repoRefsExtras(id).then((res) => {
        if (res.worktrees) {
          extras.worktreeList = res.worktrees;
        } else if (res.worktreesError) {
          session.reportError(res.worktreesError);
        }
      }, session.reportError);
      return `Proposed changes from ${wt.branch ?? wt.path}`;
    });
  };

  deleteBranch = async (branch: string, remote?: string) => {
    const { session } = this.deps;
    if (remote) {
      this.deps.nav.ask = { kind: "deleteBranch", type: "remote", branch, remote };
      return;
    }
    const ok = await this.write((id) => deleteBranch(id, branch, false), `Deleted ${branch} · Ctrl+Z undoes it`, `Deleting ${branch}…`);
    if (!ok && session.error?.kind === "notFullyMerged") {
      session.error = null;
      this.deps.nav.ask = { kind: "deleteBranch", type: "forceLocal", branch };
    }
  };

  confirmDeleteBranch = (a: AskOf<"deleteBranch">) => {
    if (a.type === "remote" && a.remote) {
      const remote = a.remote;
      const { session } = this.deps;
      void session.task(`Deleting ${remote}/${a.branch}…`, async (id) => {
        const next = await deleteRemoteBranch(id, remote, a.branch);
        if (!session.current(id)) {
          return null;
        }
        await session.presentRefs(next);
        return `Deleted ${remote}/${a.branch}`;
      });
    } else {
      void this.write((id) => deleteBranch(id, a.branch, true), `Deleted ${a.branch} · Ctrl+Z undoes it`, `Deleting ${a.branch}…`);
    }
  };

  runSequencer = async (a: AskOf<"sequencer">) => {
    const { session } = this.deps;
    const pick = a.op === "cherryPick";
    const ok = await this.write(
      (id) => (pick ? cherryPick(id, a.id) : revertCommit(id, a.id)),
      undefined,
      `${pick ? "Cherry-picking" : "Reverting"} ${a.shortId}…`,
    );
    if (ok && !session.sequencer) {
      session.notice = `${pick ? "Cherry-picked" : "Reverted"} ${a.shortId} · Ctrl+Z undoes it`;
    }
  };

  dialogActions: DialogActions = {
    merge: (a) => this.startMerge(a.rev, a.label),
    rebase: (a) => this.startRebase(a.onto),
    pull: (_, strategy, remember) => this.startPull(strategy, remember),
    push: (_, opts) => this.startPush(opts),
    branch: (a, name, checkoutNew) => this.submitBranch(a, name, checkoutNew),
    deleteBranch: (a) => this.confirmDeleteBranch(a),
    deleteRemoteTag: (a) => void this.confirmDeleteRemoteTag(a),
    forceUnlock: (a) => void this.unlock(a.path, true),
    reset: (a, mode: ResetMode) =>
      this.write((id) => resetRepo(id, a.id, mode), `Reset (${mode}) to ${a.shortId} · Ctrl+Z undoes it`, `Resetting (${mode}) to ${a.shortId}…`),
    sequencer: (a) => this.runSequencer(a),
    stash: ({ paths }, message, includeUntracked) =>
      paths
        ? this.write(
            (id) => stashFiles(id, message, paths),
            `Stashed ${paths.length === 1 ? paths[0] : plural(paths.length, "file")} · Ctrl+Z undoes it`,
            "Stashing…",
          )
        : this.write((id) => stashSave(id, message, includeUntracked), "Stashed changes · Ctrl+Z undoes it", "Stashing…"),
    ignore: ({ path }, scope) =>
      this.write((id) => ignorePath(id, path, scope), "Added to .gitignore · Ctrl+Z undoes it", "Updating .gitignore…"),
    tag: (a, name, message) =>
      this.write((id) => createTag(id, name, a.target, message), `Created tag ${name}`, `Creating tag ${name}…`),
  };

  openPrForBranch = async (branch: string) => {
    const { session } = this.deps;
    if (!session.opened) {
      return;
    }
    try {
      const url = await prUrl(session.opened.id, branch);
      if (url) {
        await openExternalUrl(url);
      } else {
        session.notice = "No GitHub or Bitbucket remote found for this branch";
      }
    } catch (err) {
      this.deps.session.reportError(err);
    }
  };

  commitThenPull = () => {
    this.pullAfterCommit = true;
    this.deps.watch.dismiss();
    this.deps.nav.goToCommit();
  };

  /** Downloads what the followed scenes miss, whatever its size. */
  downloadForScenes = () => {
    const { session, follow } = this.deps;
    return session.network("lfs", async (id) => {
      const followed = await lfsPartialUpdate(id, null, null);
      if (!session.current(id)) {
        return null;
      }
      follow.dismissWaiting();
      return followedNotice(followed) ?? "LFS files are up to date";
    });
  };

  followScene = (scene: SceneShare) => {
    const { session, follow } = this.deps;
    follow.dismissOffer();
    return session.network("lfs", async (id) => {
      const followed = await lfsFollowScene(id, scene.path);
      return session.current(id) ? (followedNotice(followed) ?? `Following ${scene.path}`) : null;
    });
  };

  copyHash = (row: Row) => {
    const { session } = this.deps;
    navigator.clipboard.writeText(row.id).then(
      () => {
        session.notice = `Copied ${row.shortId}`;
      },
      (err) => session.reportError(`Couldn't copy the hash: ${err}`),
    );
  };

  commit = async (message: string, options?: CommitOptions) => {
    if (!(await this.write((id) => commit(id, message, options), undefined, options?.amend ? "Amending…" : "Committing…"))) {
      throw new Error("commit failed");
    }
    if (this.pullAfterCommit) {
      this.pullAfterCommit = false;
      void this.startPull("auto", false);
    }
  };
}
