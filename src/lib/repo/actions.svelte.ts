import { getContext, setContext, tick, untrack } from "svelte";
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
  graphRowOf,
  hunkHeader,
  ignorePath,
  lfsFollowCheck,
  lfsLock,
  lfsPartialPlan,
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
  proposalsList,
  proposeFromWorktree,
  pull,
  push,
  pushTag,
  rebase,
  redo,
  renameBranch,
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
  unityConfigureSmartMerge,
  unityRemergeConflicts,
  unstage,
  unstageHunk,
  unstageLines,
  worktreesList,
  writeCommitGraph,
  type CheckoutOption,
  type CommitOptions,
  type ComparePoint,
  type Hunk,
  type LineSelect,
  type Opened,
  type OpEntry,
  type OverlapFile,
  type PartialState,
  type PullStrategy,
  type RepoState,
  type ResetMode,
  type Row,
  type SceneShare,
  type Side,
  type Status,
  type WorktreeInfo,
} from "$lib/api";
import { rev as compareRev, WORKING_COPY } from "$lib/compare/points";
import type { PaletteRepoActions } from "$lib/components/CommandPalette.svelte";
import { grouped, type MenuContent, type MenuItem, type OpenMenu } from "$lib/components/ContextMenu.svelte";
import { detailCommit, type Detail, type ProposalFocus } from "$lib/components/DetailPane.svelte";
import type { Ask, AskOf, DialogActions, PushOptions } from "$lib/components/RepoDialogs.svelte";
import { blockingFiles, type FixId } from "$lib/errors";
import { checkoutLabel, checkoutTarget } from "$lib/graph/checkout";
import {
  inTextField,
  isFetchKey,
  isFindKey,
  isNewBranchKey,
  isPullKey,
  isPushKey,
  isSidebarKey,
  isSplitKey,
  isSwitchBranchKey,
  opLogKey,
  paneKey,
} from "$lib/keys";
import { launchItems } from "$lib/launch";
import { followedNotice, type LfsFollow } from "$lib/lfs/follow.svelte";
import { withScene } from "$lib/lfs/partial";
import type { Conflicts } from "$lib/merge/conflicts.svelte";
import type { OverlapWatch } from "$lib/overlap/watch.svelte";
import { isTip, type HistoryEdits, type RowEdit } from "$lib/plan/edits.svelte";
import { toggleSplit } from "$lib/prefs.svelte";
import { refsMenu, stashMenu, type RefMenuContext } from "$lib/refs/menus";
import { plural, repoName } from "$lib/text";
import { age } from "$lib/time";
import type { BodyLayout } from "$lib/windowFit";
import { stageable } from "$lib/working";
import type { RepoExtras } from "./extras.svelte";
import { proposalMenu, workingMenu } from "./rowMenus";
import type { RepoSession } from "./session.svelte";

export interface RepoActionsDeps {
  session: RepoSession;
  conflicts: Conflicts;
  extras: RepoExtras;
  edits: HistoryEdits;
  watch: OverlapWatch;
  follow: LfsFollow;
  getLayout: () => BodyLayout;
  getActive: () => boolean;
  getSuspended: () => boolean;
  openFind: () => void;
  toggleSidebar: () => void;
  closeDrawerToInspector: () => void;
  isSideOpen: () => boolean;
  closeSidebar: () => void;
  getShownPane: () => "history" | "inspector";
  setShownPane: (pane: "history" | "inspector") => void;
  revealRow: (row: number) => void;
  focusGraph: () => void;
  focusWorking: () => void;
  focusCommit: () => void;
  getRootEl: () => HTMLElement | null;
  onopensettings?: (section?: string) => void;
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

function hasSide(s: Status, filePath: string, side: Side): boolean {
  const entry = s.entries.find((e) => e.path === filePath);
  return side === "staged" ? !!entry?.index : !!entry && (!!entry.worktree || entry.kind === "untracked");
}

const fileCountLabel = (paths: string[]) => (paths.length === 1 ? paths[0] : `${paths.length} files`);

export class RepoActions {
  detail = $state<Detail | null>(null);
  selectedRow = $state<number | null>(null);
  selectedCommit = $derived(detailCommit(this.detail));
  selectedFile = $state<{ path: string; side: Side } | null>(null);
  pullAfterCommit = $state(false);
  comparing = $state<{ a: ComparePoint; b: ComparePoint; file: string | null; key: number } | null>(null);
  rowMenu = $state<{ row: Row; x: number; y: number } | null>(null);
  checkoutMenu = $state.raw<OpenMenu | null>(null);
  ask = $state<Ask | null>(null);
  inspector = $state<"working" | "oplog">("working");
  pickingBranch = $state(false);

  dialogOpen = $derived(!!this.ask || this.pickingBranch || !!this.rowMenu || !!this.checkoutMenu);
  currentProposal = $derived.by(() => {
    const d = this.detail;
    return d?.kind === "proposal" ? (this.deps.extras.proposalList.find((p) => p.id === d.id) ?? null) : null;
  });
  branchName = $derived.by(() => {
    const s = this.deps.session.status;
    return !s ? "" : s.head.kind === "detached" ? s.head.id.slice(0, 7) : s.head.name;
  });
  upstreamLine = $derived.by(() => {
    const branch = this.deps.extras.currentBranch;
    if (!branch?.upstream) {
      return null;
    }
    const { ahead, behind, upstream } = branch;
    const apart = ahead || behind;
    const fetched = this.deps.extras.branchData?.fetched;
    return {
      state: apart ? `↑${ahead} ↓${behind}` : "Up to date",
      upstream: apart ? ` against ${upstream}` : ` with ${upstream}`,
      fetched: ` · ${fetched ? `fetched ${age(fetched) === "now" ? "just now" : `${age(fetched)} ago`}` : "never fetched"}`,
    };
  });

  /**
   * What the toolbar, the keys and the palette may run now: one rule per command, the strictest
   * any of them had. Undo / redo are the exception (Max, 2026-11-30): they queue while busy, and
   * with nothing to undo git's reason shows in the banner.
   */
  can = $derived.by(() => {
    const { session, conflicts, edits } = this.deps;
    const opened = !!session.opened;
    const pulling = session.fetching?.op === "pull";
    const busy = session.busy || pulling;
    const conflicted = !!conflicts.view;
    const planning = !!edits.planning;
    // A network action while another runs queues behind it in the backend (R19).
    const remote = opened && !session.busy && !conflicted && !planning;
    return {
      fetch: opened,
      pull: remote && !!this.deps.extras.currentBranch?.upstream,
      push: remote && session.status?.head.kind === "branch",
      stash: opened && !busy && !conflicted && !planning && !!session.status?.entries.length,
      undo: opened && !planning && !pulling,
      redo: opened && !planning && !pulling,
      newBranch: opened && !conflicted && !planning,
      switchBranch: opened && !conflicted && !planning && !session.rebasing,
      find: opened && !conflicted && !this.comparing,
      sidebar: opened && this.deps.getLayout() !== "full",
    };
  });

  private compareKey = 0;
  private guardSeq = 0;
  private checkoutSeq = 0;

  constructor(private readonly deps: RepoActionsDeps) {}

  closeDetail = () => {
    this.detail = null;
    this.selectedRow = null;
  };

  reportError = (message: string) => {
    this.deps.session.error = message;
  };

  fromDrawer = <A extends unknown[]>(run: (...args: A) => void) => {
    return (...args: A) => {
      this.deps.closeDrawerToInspector();
      run(...args);
    };
  };

  write = (run: (id: number) => Promise<Opened>, done: string | undefined, label: string): Promise<boolean> =>
    this.deps.session.write(run, done, label);

  writeStatus = (run: (id: number) => Promise<Opened>, done: string | undefined, label: string): Promise<boolean> =>
    this.deps.session.writeStatus(run, done, label);

  beforeShow = (next: Opened, state: RepoState) => {
    const prev = this.deps.session.opened;
    if (next.id !== prev?.id) {
      this.closeDetail();
    } else if (next.graphVersion !== prev.graphVersion) {
      this.keepDetail(next.id);
    }
    if (next.id !== prev?.id || (this.selectedFile && !hasSide(state.status, this.selectedFile.path, this.selectedFile.side))) {
      this.selectedFile = null;
    }
    this.deps.conflicts.beforeShow(next, state);
  };

  private keepDetail(id: number) {
    this.selectedRow = null;
    if (this.detail?.kind === "stash" || this.detail?.kind === "proposal") {
      this.detail = null;
    }
    const commitId = this.selectedCommit;
    if (!commitId) {
      return;
    }
    graphRowOf(id, commitId).then(
      (row) => {
        if (this.selectedCommit !== commitId) {
          return;
        }
        if (row != null) {
          this.selectedRow = row;
        } else {
          this.closeDetail();
        }
      },
      (err) => {
        if (this.selectedCommit !== commitId || !this.deps.session.current(id)) {
          return;
        }
        console.error("find the open commit:", err);
        this.closeDetail();
      },
    );
  }

  private get busy(): boolean {
    const { session } = this.deps;
    return session.busy || session.fetching?.op === "pull";
  }

  /** Why an entry that writes can't run now, `null` when it can. */
  get root(): string {
    return this.deps.session.opened?.root ?? "";
  }

  get waiting(): string | null {
    return this.busy ? "another action is running" : null;
  }

  /** As `waiting`, for what a stopped merge or rebase also blocks. */
  get blocked(): string | null {
    return this.waiting ?? (this.conflicted ? this.deps.session.stopped : null);
  }

  private get conflicted(): boolean {
    return !!this.deps.conflicts.view;
  }

  private newBranchHere(): Ask {
    return {
      kind: "branch",
      mode: "create",
      at: this.selectedCommit,
      atLabel: this.selectedCommit ? this.selectedCommit.slice(0, 7) : null,
    };
  }

  private newTagHere(): Ask {
    return {
      kind: "tag",
      target: this.selectedCommit,
      targetLabel: this.selectedCommit ? this.selectedCommit.slice(0, 7) : null,
    };
  }

  private get commands(): Record<"fetch" | "pull" | "push" | "stash" | "undo" | "redo" | "newBranch" | "switchBranch" | "find" | "sidebar", () => void> {
    return {
      fetch: () => this.startFetch(),
      pull: () => this.startPull("auto", false),
      push: () => {
        this.ask = { kind: "push", initialForce: false };
      },
      stash: () => {
        this.ask = { kind: "stash" };
      },
      undo: () => this.revert("undo"),
      redo: () => this.revert("redo"),
      newBranch: () => {
        this.ask = this.newBranchHere();
      },
      switchBranch: () => {
        this.pickingBranch = !this.pickingBranch;
      },
      find: () => this.deps.openFind(),
      sidebar: () => this.deps.toggleSidebar(),
    };
  }

  command = (name: keyof RepoActions["can"]) => {
    if (this.can[name]) {
      this.commands[name]();
    }
  };

  runFetch = () => this.command("fetch");
  runPull = () => this.command("pull");
  runPush = () => this.command("push");
  runStash = () => this.command("stash");
  runUndo = () => this.command("undo");
  runRedo = () => this.command("redo");
  pickBranch = () => this.command("switchBranch");
  toggleSidebar = () => this.command("sidebar");
  newBranchFromDetached = () => {
    this.ask = { kind: "branch", mode: "create", at: null, atLabel: `detached HEAD (${this.branchName})` };
  };

  /** `file`: the one whose diff shows first. */
  openCompare = (a: ComparePoint, b: ComparePoint, file: string | null = null) => {
    this.rowMenu = null;
    this.comparing = { a, b, file, key: ++this.compareKey };
  };

  rowPoint = (row: Row): ComparePoint => (row.wip ? WORKING_COPY : compareRev(row.id));

  /** The checked-out branch, else HEAD: the other side of every "Compare with current". */
  currentPoint = (): ComparePoint => compareRev(this.deps.extras.currentBranch?.name ?? "HEAD");

  takeFromCompare = (rev: string, path: string) => {
    void this.write((id) => takeVersion(id, rev, path), `Took ${path} from ${rev} · Ctrl+Z undoes it`, `Taking ${path} from ${rev}…`);
  };

  private async guardAssets(label: string, range: string, run: () => void) {
    const { session, extras } = this.deps;
    const opened = session.opened;
    if (!opened || !extras.unityState?.isUnity || !extras.unityState.editorOpen) {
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
        this.ask = { kind: "openAssets", label, run };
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
  #held = $state.raw<{ option: CheckoutOption; error: string } | null>(null);
  readonly heldSwitch = $derived.by(() => {
    const held = this.#held;
    const blocking = held && held.error === this.deps.session.error ? blockingFiles(held.error) : null;
    if (!held || !blocking) {
      return null;
    }
    const { files, untracked } = blocking;
    const first = files[0].slice(files[0].lastIndexOf("/") + 1);
    const rest = files.length > 1 ? ` and ${plural(files.length - 1, "other file")}` : "";
    return {
      title: `Can't switch to ${checkoutTarget(held.option).name} yet`,
      text: untracked ? `it has its own ${first}${rest}, which would replace yours` : `your edits to ${first}${rest} would be overwritten`,
      actions: [
        {
          label: "Commit first",
          run: () => {
            this.deps.session.error = null;
            this.goToCommit();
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
      this.ask = { kind: "branch", mode: "checkoutRemote", remoteBranch: option.remote };
      return;
    }
    this.switchTo(option, (id) => checkoutOption(id, option), `Checked out ${checkoutTarget(option).name} · Ctrl+Z undoes it`);
  }

  /** Switches to `local`, created to track `remote` (`origin/x`); asks for a name when there is a branch called so. */
  checkoutRemoteBranch = (remote: string, local: string) => {
    this.runCheckout({ kind: "track", remote, local, taken: !!this.localBranch(local) });
  };

  checkoutRow = async (row: Row, x: number, y: number) => {
    const { session } = this.deps;
    if (!session.opened || this.busy || this.conflicted) {
      return;
    }
    const id = session.opened.id;
    const mine = ++this.checkoutSeq;
    let options: CheckoutOption[];
    try {
      options = await session.activity("Loading checkout options…", () => checkoutOptions(id, row.id));
    } catch (err) {
      if (mine === this.checkoutSeq && session.current(id)) {
        session.error = String(err);
      }
      return;
    }
    if (mine !== this.checkoutSeq || !session.current(id) || this.busy || this.conflicted) {
      return;
    }
    if (options.length === 1) {
      this.runCheckout(options[0]);
    } else if (options.length > 1) {
      this.checkoutMenu = { x, y, items: options.map((o) => ({ label: checkoutLabel(o), run: () => this.runCheckout(o) })) };
    }
  };

  refreshLocks = (repoId?: number) => {
    const id = repoId ?? this.deps.session.id;
    if (id !== null) {
      this.deps.extras.refreshLocks(id, this.deps.session);
    }
  };

  lockFile = (filePath: string) => {
    return this.deps.session.task(`Locking ${filePath}…`, async (id) => {
      await lfsLock(id, filePath);
      this.refreshLocks(id);
      return `Locked ${filePath}`;
    });
  };

  /** Unlocks a file of yours; `force` on someone else's asks first, naming them. */
  unlockFile = (filePath: string, force = false) => {
    if (force) {
      const owner = this.deps.extras.locks.find((l) => l.path === filePath)?.owner ?? "Someone";
      this.ask = { kind: "forceUnlock", path: filePath, owner };
      return;
    }
    void this.unlock(filePath, false);
  };

  private unlock = (filePath: string, force: boolean) => {
    return this.deps.session.task(`Unlocking ${filePath}…`, async (id) => {
      await lfsUnlock(id, filePath, force);
      this.refreshLocks(id);
      return `Unlocked ${filePath}`;
    });
  };

  setupAndRemergeUnity = () => {
    const { session, extras } = this.deps;
    return session.task("Re-merging Unity files…", async (id) => {
      extras.unityState = await unityConfigureSmartMerge(id, null);
      await session.present(await unityRemergeConflicts(id));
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

  handleErrorFix = (fix: FixId) => {
    if (!this.deps.session.opened) {
      return;
    }
    if (fix === "fetch" || fix === "fetchPrune") {
      void this.startFetch(fix === "fetchPrune");
    } else if (fix === "pull") {
      void this.startPull("auto", false);
    } else if (fix === "stash") {
      this.ask = { kind: "stash" };
    } else if (fix === "settings") {
      this.deps.onopensettings?.();
    } else if (fix === "forcePush") {
      this.ask = { kind: "push", initialForce: true };
    } else if (fix === "abortMerge") {
      this.deps.conflicts.abortMerge();
    }
  };

  toggleOpLog = () => {
    this.inspector = this.inspector === "oplog" ? "working" : "oplog";
    this.closeDetail();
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
    const { session, extras } = this.deps;
    return session.network("fetch", async (id) => {
      const next = await fetchRemotes(id, prune);
      if (!session.current(id)) {
        return null;
      }
      await session.presentRefs(next);
      extras.overlapBump++;
      return "Fetched";
    });
  };

  startPull = (strategy: PullStrategy, remember: boolean) => {
    const { session, follow, extras } = this.deps;
    return session.network("pull", async (id) => {
      const { opened: next, outcome, lfs: followed } = await pull(id, strategy, remember);
      if (!session.current(id)) {
        return null;
      }
      if (outcome.kind === "upToDate" || outcome.kind === "diverged") {
        await session.presentRefs(next);
        extras.overlapBump++;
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
        this.ask = { kind: "pull", ahead: outcome.ahead, behind: outcome.behind, upstream: outcome.upstream };
        return null;
      }
      const lfsLine = followed ? followedNotice(followed) : null;
      if (followed) {
        follow.pulled(followed);
      }
      return lfsLine ? `${PULLED_NOTICE[outcome.kind]} · ${lfsLine}` : PULLED_NOTICE[outcome.kind];
    });
  };

  pullAuto = () => {
    void this.startPull("auto", false);
  };

  startPush = (opts: PushOptions) => {
    const { session, extras } = this.deps;
    return session.network("push", async (id) => {
      const next = await push(id, opts.remote, opts.branch, opts.remoteBranch, opts.setUpstream, opts.forceWithLease);
      const unlockFailed: string[] = [];
      if (opts.unlockPaths.length > 0) {
        session.progress(id, "push", {
          phase: opts.unlockPaths.length === 1 ? "Unlocking LFS file" : `Unlocking ${opts.unlockPaths.length} LFS files`,
          percent: 0,
          done: 0,
          total: 0,
          bytes: null,
          cancellable: false,
        });
        await Promise.all(
          opts.unlockPaths.map((path) =>
            lfsUnlock(id, path, false).catch((err) => {
              console.error(`unlock ${path} after push:`, err);
              unlockFailed.push(path);
            }),
          ),
        );
      }
      if (!session.current(id)) {
        return null;
      }
      const { edits } = this.deps;
      if (edits.done?.branch === opts.branch) {
        edits.done = { ...edits.done, pushed: null };
      }
      await session.presentRefs(next);
      extras.overlapBump++;
      if (opts.unlockPaths.length > 0 && extras.locksSupported) {
        this.refreshLocks(id);
      }
      if (unlockFailed.length > 0) {
        session.error = `Pushed, but failed to unlock LFS ${unlockFailed.length === 1 ? "file" : "files"}: ${unlockFailed.join(", ")}`;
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
    const into = this.branchName;
    void this.guardAssets(`Merge ${label} into ${into}`, `HEAD...${rev}`, async () => {
      if ((await this.write((id) => merge(id, rev), undefined, `Merging ${label} into ${into}…`)) && !session.merging) {
        session.notice = `Merged ${label} into ${into}`;
      }
    });
  };

  openMerge = (branch: string) => {
    this.ask = { kind: "merge", rev: branch, label: branch };
  };

  openRebase = (branch: string) => {
    this.ask = { kind: "rebase", onto: branch };
  };

  openStash = () => {
    this.ask = { kind: "stash" };
  };

  openStashFiles = (paths: string[]) => {
    this.ask = { kind: "stash", paths };
  };

  openIgnore = (path: string) => {
    this.ask = { kind: "ignore", path };
  };

  compareWithHead = (path: string) => {
    this.openCompare(compareRev("HEAD"), WORKING_COPY, path);
  };

  /** `name`: what the branch's name starts as. */
  openBranchCreate = (at?: string, name?: string) => {
    this.ask = { kind: "branch", mode: "create", at: at ?? null, atLabel: at ?? null, name };
  };

  openBranchRename = (branch: string) => {
    this.ask = { kind: "branch", mode: "rename", currentName: branch };
  };

  openCheckoutRemote = (remoteBranch: string) => {
    this.ask = { kind: "branch", mode: "checkoutRemote", remoteBranch };
  };

  openTagCreate = () => {
    this.ask = this.newTagHere();
  };

  compareBranch = (branch: string) => {
    this.openCompare(this.currentPoint(), compareRev(branch));
  };

  compareTag = (tag: string) => {
    this.openCompare(compareRev(tag), this.currentPoint());
  };

  setBranchUpstream = (branch: string, upstream: string | null) => {
    void this.write(
      (id) => setUpstream(id, branch, upstream),
      upstream ? `Tracking ${upstream}` : `Cleared upstream for ${branch}`,
      "Setting upstream…",
    );
  };

  /** Merging a commit from the history into the checked-out branch: by its branches, else by id. */
  mergeItems = (row: Row): MenuItem[] => {
    const { session } = this.deps;
    if (row.wip || row.stash != null || session.status?.head.kind !== "branch") {
      return [];
    }
    const into = this.branchName;
    const why = this.waiting ?? session.stopped ?? (row.place === "elsewhere" ? null : `already in ${into}`);
    const names = row.labels.flatMap((l) =>
      (l.kind === "branch" && !l.current) || l.kind === "remote" ? [l.name] : [],
    );
    if (names.length === 0) {
      return [
        {
          label: `Merge into ${into}…`,
          why,
          run: () => {
            this.ask = { kind: "merge", rev: row.id, label: `commit ${row.shortId}` };
          },
        },
      ];
    }
    return names.map((name) => ({
      label: `Merge ${name} into ${into}…`,
      why,
      run: () => {
        this.ask = { kind: "merge", rev: name, label: name };
      },
    }));
  };

  startRebase = async (onto: string) => {
    const { session } = this.deps;
    const branch = this.branchName;
    void this.guardAssets(`Rebase ${branch} onto ${onto}`, `${onto}...HEAD`, async () => {
      if ((await this.write((id) => rebase(id, onto), undefined, `Rebasing ${branch} onto ${onto}…`)) && !session.rebasing) {
        session.notice = `Rebased ${branch} onto ${onto} · Ctrl+Z undoes it`;
      }
    });
  };

  editRow = (row: Row, edit: RowEdit) => this.deps.edits.edit(row, edit);

  /** A commit's own actions: in its graph menu, and at the bottom of the commit view. */
  commitActions = (c: { id: string; shortId: string; subject: string }): { create: MenuItem[]; apply: MenuItem[] } => {
    const waiting = this.waiting;
    const stopped = this.deps.session.stopped;
    const headKind = this.deps.session.status?.head.kind;
    return {
      create: [
        {
          label: "New branch here…",
          hint: "Ctrl+B",
          why: waiting,
          run: () => {
            this.ask = { kind: "branch", mode: "create", at: c.id, atLabel: `${c.shortId} "${c.subject}"` };
          },
        },
        {
          label: "New tag here…",
          why: waiting,
          run: () => {
            this.ask = { kind: "tag", target: c.id, targetLabel: `${c.shortId} "${c.subject}"` };
          },
        },
      ],
      apply: [
        {
          label: "Cherry-pick…",
          why: waiting ?? stopped,
          run: () => {
            this.ask = { kind: "sequencer", op: "cherryPick", id: c.id, shortId: c.shortId, subject: c.subject };
          },
        },
        {
          label: "Revert…",
          why: waiting ?? stopped,
          run: () => {
            this.ask = { kind: "sequencer", op: "revert", id: c.id, shortId: c.shortId, subject: c.subject };
          },
        },
        {
          label: `Reset ${this.branchName || "branch"} to here…`,
          why: waiting ?? (headKind === "branch" ? null : "no branch checked out"),
          run: () => {
            this.ask = { kind: "reset", id: c.id, shortId: c.shortId, subject: c.subject };
          },
        },
      ],
    };
  };

  commitDetailActions = (c: { id: string; shortId: string; subject: string }): MenuItem[] => {
    // The view already says which commit.
    const { create, apply } = this.commitActions(c);
    return [...create, ...apply].map((item) => ({ ...item, label: item.label.replace(/( to)? here…$/, "…") }));
  };

  localBranch = (name: string) => this.deps.extras.branchData?.local.find((b) => b.name === name) ?? null;

  /** What the menus of branches, tags and stashes act with. */
  refs = (): RefMenuContext => ({
    current: this.deps.extras.currentBranch?.name ?? null,
    remotes: this.deps.extras.branchData?.remotes ?? [],
    waiting: this.waiting,
    blocked: this.blocked,
    oncheckout: this.guardedCheckout,
    oncheckoutremote: this.openCheckoutRemote,
    onmerge: this.openMerge,
    onrebase: this.openRebase,
    oncompare: this.compareBranch,
    oncomparetag: this.compareTag,
    oncreatebranch: this.openBranchCreate,
    onrenamebranch: this.openBranchRename,
    ondeletebranch: this.deleteBranch,
    onsetupstream: this.setBranchUpstream,
    onopenpr: this.openPrForBranch,
    onstashapply: this.stashApply,
    onstashpop: this.stashPop,
    onstashdrop: this.stashDrop,
    onselecttag: this.selectTagFromDrawer,
    onpushtag: this.pushTag,
    ondeletetag: this.deleteTag,
    ondeleteremotetag: this.deleteRemoteTag,
  });

  /** The branches and tags of a history row, from its "+N". */
  openRefs = (row: Row, x: number, y: number) => {
    const { branchData, tagList } = this.deps.extras;
    this.checkoutMenu = { x, y, ...refsMenu(this.refs(), row.labels, branchData?.local ?? [], tagList) };
  };

  /** The menu of any history row: a commit, the uncommitted changes, a stash or a proposal. */
  rowMenuContent = (row: Row, x: number, y: number): MenuContent => {
    const { session, extras } = this.deps;
    if (row.wip && session.status) {
      return workingMenu(this, session.status);
    }
    const proposal = row.proposal && extras.proposalList.find((p) => p.id === row.proposal);
    if (proposal) {
      return proposalMenu(this, proposal);
    }
    if (row.stash != null) {
      return stashMenu(this.refs(), { index: row.stash, message: row.subject });
    }
    return { title: row.shortId, detail: row.subject, items: this.menuItems(row, x, y) };
  };

  menuItems = (row: Row, x: number, y: number): MenuItem[] => {
    const { create, apply } = this.commitActions(row);
    const edit = (edit: RowEdit, label: string, hint: string): MenuItem => ({
      label,
      hint,
      why: this.waiting ?? this.deps.edits.blocked(row, edit),
      run: () => this.editRow(row, edit),
    });
    return grouped(
      [{ label: "Check out", hint: "Dbl-click", why: this.blocked, run: () => this.checkoutRow(row, x, y) }, ...create],
      [
        edit("reword", isTip(row) ? "Reword" : "Reword…", "R"),
        edit("fixup", "Fixup into parent", "F"),
        edit("drop", "Drop", "D"),
        edit("plan", "Edit history from here…", "Shift+E"),
      ],
      [...this.mergeItems(row), ...apply],
      [
        {
          label: `Compare with ${this.deps.extras.currentBranch?.name ?? "HEAD"}`,
          hint: "Ctrl+click",
          run: () => this.openCompare(compareRev(row.id), this.currentPoint()),
        },
        { label: "Compare with working copy", run: () => this.openCompare(compareRev(row.id), WORKING_COPY) },
      ],
      [{ label: "Copy hash", hint: "Ctrl+C", run: () => this.copyHash(row) }],
    );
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

  deleteRemoteTag = (remote: string, name: string) => {
    this.ask = { kind: "deleteRemoteTag", remote, tag: name };
  };

  private confirmDeleteRemoteTag = ({ remote, tag: name }: AskOf<"deleteRemoteTag">) => {
    return this.deps.session.network("push", async (id) => {
      await deleteRemoteTag(id, remote, name);
      return `Deleted tag ${name} on ${remote}`;
    });
  };

  pruneOpLog = () => {
    const { session, extras } = this.deps;
    return session.task("Pruning op log…", async (id) => {
      extras.opStats = await opLogPrune(id);
      extras.opLogBump++;
      return "Pruned old op-log entries";
    });
  };

  optimizeCommitGraph = () => {
    return this.deps.session.task("Writing commit-graph cache…", async (id) => {
      await writeCommitGraph(id);
      return "Commit-graph cache updated";
    });
  };

  inspectCommit = (commitId: string) => {
    const { session } = this.deps;
    this.inspector = "working";
    this.detail = { kind: "commit", id: commitId };
    if (!session.opened) {
      return;
    }
    const id = session.opened.id;
    // The graph scrolls to it and selects it too; a commit the graph doesn't show stays open unselected.
    graphRowOf(id, commitId).then(
      (row) => {
        if (row != null && session.current(id) && this.selectedCommit === commitId) {
          this.deps.revealRow(row);
        }
      },
      (err) => console.error("find the picked commit:", err),
    );
  };

  openFileInspect = (path: string, mode: "history" | "blame") => {
    this.detail = { kind: "file", path, mode, rev: null, from: this.selectedCommit };
  };

  openFileHistory = (path: string) => this.openFileInspect(path, "history");
  openFileBlame = (path: string) => this.openFileInspect(path, "blame");

  /** `focus`: the control of its view to go to. */
  showProposal = (id: string, focus?: ProposalFocus) => {
    this.deps.edits.done = null;
    this.inspector = "working";
    this.detail = { kind: "proposal", id, focus };
  };

  /** Scrolls the history to a commit, stash or proposal and selects it. */
  revealInGraph = (commitId: string) => {
    const { session } = this.deps;
    const id = session.id;
    if (id === null) {
      return;
    }
    this.deps.closeSidebar();
    this.deps.setShownPane("history");
    graphRowOf(id, commitId).then(
      (row) => {
        if (session.current(id)) {
          if (row == null) {
            session.notice = "It isn't in the history";
          } else {
            this.deps.revealRow(row);
          }
        }
      },
      (err) => this.reportError(String(err)),
    );
  };

  goToCommit = () => {
    this.openWorkingFromDrawer();
    void tick().then(() => this.deps.focusCommit());
  };

  stageEverything = () => {
    const entries = this.deps.session.status?.entries ?? [];
    this.stage(stageable(entries, entries.map((e) => e.path), this.pending));
  };

  openSettings = (section?: string) => this.deps.onopensettings?.(section);

  approveProposal = async (proposalId: string, message: string, selectedPaths: string[]) => {
    const ok = await this.write(
      (id) => proposalApprove(id, proposalId, selectedPaths, message),
      "Proposal approved and committed · Ctrl+Z undoes it",
      "Committing proposal…",
    );
    if (ok) {
      this.detail = null;
    }
  };

  requestProposalChanges = (proposalId: string, comment: string) => {
    const { session, extras } = this.deps;
    return session.task("Requesting changes…", async (id) => {
      const updated = await proposalRequestChanges(id, proposalId, comment);
      extras.proposalList = extras.proposalList.map((p) => (p.id === updated.id ? updated : p));
      return "Requested changes on proposal";
    });
  };

  rejectProposals = async (proposalIds: string[]) => {
    const { session, extras } = this.deps;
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
        const inbox = await proposalsList(id);
        if (session.current(id)) {
          extras.showInbox(inbox);
        }
      } catch (err) {
        console.error("proposals refresh:", err);
      }
    } else if (ok && this.detail?.kind === "proposal" && proposalIds.includes(this.detail.id)) {
      this.detail = null;
    }
  };

  removeUnreadableProposal = (proposalId: string) =>
    this.write((id) => proposalRemove(id, proposalId), "Unreadable proposal removed", "Removing proposal…");

  rejectSingleProposal = (proposalId: string) => {
    void this.rejectProposals([proposalId]);
  };

  selectTagFromDrawer = this.fromDrawer((id: string) => this.inspectCommit(id));
  selectProposalFromDrawer = this.fromDrawer((id: string) => this.showProposal(id));
  selectStashFromDrawer = this.fromDrawer((index: number) => {
    this.detail = { kind: "stash", index };
    this.deps.edits.done = null;
  });
  openWorkingFromDrawer = this.fromDrawer(() => {
    this.inspector = "working";
    this.deps.edits.done = null;
    this.closeDetail();
  });
  toggleOpLogFromDrawer = this.fromDrawer(() => this.toggleOpLog());

  runRestack = (topBranch: string, onto: string) => {
    return this.write(
      (id) => restack(id, topBranch, onto),
      `Restacked ${topBranch} onto ${onto} · Ctrl+Z undoes it`,
      `Restacking ${topBranch} onto ${onto}…`,
    );
  };

  openStackPr = (url: string) => {
    openExternalUrl(url).catch((err) => {
      this.deps.session.error = String(err);
    });
  };

  draftCommitMessage = async (): Promise<string | null> => {
    const { session } = this.deps;
    if (!session.opened) {
      return null;
    }
    let drafted: string | null = null;
    await session.task("Drafting commit message…", async (id) => {
      drafted = await aiDraftCommitMessage(id);
    });
    return drafted;
  };

  proposeWorktree = (wt: WorktreeInfo) => {
    const { session, extras } = this.deps;
    return session.task(`Importing ${wt.branch ?? wt.path}…`, async (id) => {
      const created = await proposeFromWorktree(
        id,
        wt.path,
        `Worktree changes from ${wt.branch ?? "detached"}`,
        "Imported from linked agent worktree",
        "worktree",
      );
      extras.proposalList = [created, ...extras.proposalList.filter((p) => p.id !== created.id)];
      this.showProposal(created.id);
      extras.worktreeList = await worktreesList(id).catch(() => extras.worktreeList);
      return `Proposed changes from ${wt.branch ?? wt.path}`;
    });
  };

  deleteBranch = async (branch: string, remote?: string) => {
    const { session } = this.deps;
    if (remote) {
      this.ask = { kind: "deleteBranch", type: "remote", branch, remote };
      return;
    }
    const ok = await this.write((id) => deleteBranch(id, branch, false), `Deleted ${branch} · Ctrl+Z undoes it`, `Deleting ${branch}…`);
    if (!ok && session.error?.includes("not fully merged")) {
      session.error = null;
      this.ask = { kind: "deleteBranch", type: "forceLocal", branch };
    }
  };

  confirmDeleteBranch = (a: AskOf<"deleteBranch">) => {
    if (a.type === "remote" && a.remote) {
      const remote = a.remote;
      const { session, extras } = this.deps;
      void session.task(`Deleting ${remote}/${a.branch}…`, async (id) => {
        const next = await deleteRemoteBranch(id, remote, a.branch);
        if (!session.current(id)) {
          return null;
        }
        await session.presentRefs(next);
        extras.overlapBump++;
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
      session.error = String(err);
    }
  };

  commitThenPull = () => {
    this.pullAfterCommit = true;
    this.deps.watch.dismiss();
    this.inspector = "working";
    this.closeDetail();
    this.deps.edits.done = null;
    void tick().then(() => this.deps.focusCommit());
  };

  seeTheirChange = async (file: OverlapFile) => {
    const { session } = this.deps;
    if (!session.opened) {
      return;
    }
    const id = session.opened.id;
    try {
      const row = await graphRowOf(id, file.newestCommit);
      if (session.current(id) && row != null) {
        this.deps.revealRow(row);
      }
    } catch (err) {
      session.error = String(err);
    }
  };

  checkLfsFollow = (id: number) => {
    const { session, follow } = this.deps;
    // Untracked: a failed download ending must not start it again.
    if (untrack(() => session.downloadingLfs)) {
      return;
    }
    return follow.check(
      id,
      () => session.opened?.root ?? null,
      (limit) => {
        if (!session.fetching && !this.conflicted) {
          return this.followLfs(null, limit);
        }
        return false;
      },
      (repo) => session.activity("Checking LFS scenes…", () => lfsFollowCheck(repo)),
    );
  };

  /** Downloads what the followed scenes miss (with `state` saved first, when given). */
  followLfs = (state: PartialState | null, limit: number | null) => {
    const { session, follow } = this.deps;
    return session.network("lfs", async (id) => {
      const followed = await lfsPartialUpdate(id, state, limit);
      if (!session.current(id)) {
        return null;
      }
      follow.dismissWaiting();
      follow.pulled(followed);
      return followedNotice(followed) ?? "LFS files are up to date";
    });
  };

  followScene = (scene: SceneShare) => {
    const { session, follow } = this.deps;
    follow.dismissOffer();
    return session.network("lfs", async (id) => {
      const plan = await lfsPartialPlan(id, null);
      const followed = await lfsPartialUpdate(id, withScene(plan.state, scene.path, true), null);
      return session.current(id) ? (followedNotice(followed) ?? `Following ${scene.path}`) : null;
    });
  };

  copyHash = (row: Row) => {
    const { session } = this.deps;
    navigator.clipboard.writeText(row.id).then(
      () => {
        session.notice = `Copied ${row.shortId}`;
      },
      (err) => {
        session.error = `Couldn't copy the hash: ${err}`;
      },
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

  selectRow = (row: Row | null) => {
    if (this.deps.edits.planning) {
      return;
    }
    if (row?.proposal) {
      this.detail = { kind: "proposal", id: row.proposal };
    } else if (row?.stash != null) {
      this.detail = { kind: "stash", index: row.stash };
    } else {
      this.detail = row && !row.wip ? { kind: "commit", id: row.id } : null;
      if (row?.wip) {
        this.inspector = "working";
      }
    }
    this.deps.edits.done = null;
  };

  private cyclePanes(step: number) {
    const rootEl = this.deps.getRootEl();
    const panes = [...(rootEl?.querySelectorAll<HTMLElement>("[data-pane]") ?? [])].filter((el) => {
      if (el.closest("[hidden], .off, .shut")) {
        return false;
      }
      const style = getComputedStyle(el);
      return style.display !== "none" && style.visibility !== "hidden";
    });
    if (panes.length === 0) {
      return;
    }
    const at = panes.findIndex((p) => p.contains(document.activeElement));
    const next = at < 0 ? panes[step > 0 ? 0 : panes.length - 1] : panes[(at + step + panes.length) % panes.length];
    const target =
      next.querySelector<HTMLElement>('[aria-current="true"], [role="listbox"], [tabindex="-1"]') ??
      next.querySelector<HTMLElement>("button:not(:disabled), textarea");
    target?.focus();
  }

  private readonly commandKeys: [(event: KeyboardEvent) => boolean, keyof RepoActions["can"]][] = [
    [isFetchKey, "fetch"],
    [isPullKey, "pull"],
    [isPushKey, "push"],
    [isNewBranchKey, "newBranch"],
    [isSwitchBranchKey, "switchBranch"],
    [isFindKey, "find"],
    [isSidebarKey, "sidebar"],
  ];

  handleKeydown = (event: KeyboardEvent) => {
    const { session, edits } = this.deps;
    if (!this.deps.getActive() || this.deps.getSuspended() || this.dialogOpen || !session.opened) {
      return;
    }
    const pane = paneKey(event);
    if (pane) {
      event.preventDefault();
      if (this.deps.getLayout() === "switch") {
        this.deps.setShownPane(pane === "graph" ? "history" : "inspector");
      }
      if (pane === "graph") {
        void tick().then(() => this.deps.focusGraph());
        return;
      }
      this.inspector = pane;
      this.closeDetail();
      edits.done = null;
      if (pane === "working") {
        void tick().then(() => this.deps.focusWorking());
      }
      return;
    }
    for (const [matches, name] of this.commandKeys) {
      if (matches(event)) {
        event.preventDefault();
        this.command(name);
        return;
      }
    }
    if (isSplitKey(event)) {
      event.preventDefault();
      toggleSplit();
      return;
    }
    if (event.key === "F6" && !event.ctrlKey && !event.altKey) {
      event.preventDefault();
      this.cyclePanes(event.shiftKey ? -1 : 1);
      return;
    }
    if (event.key === "Escape" && this.deps.isSideOpen()) {
      this.deps.closeSidebar();
      return;
    }
    if (event.key === "Escape" && !inTextField(event.target)) {
      if (this.deps.getLayout() === "switch" && this.deps.getShownPane() === "inspector") {
        this.deps.setShownPane("history");
        this.closeDetail();
      } else if (this.detail) {
        this.closeDetail();
      } else if (edits.done) {
        edits.done = null;
      } else if (this.inspector === "oplog") {
        this.inspector = "working";
      }
      return;
    }
    const kind = opLogKey(event);
    if (kind) {
      event.preventDefault();
      // A held Ctrl+Z would queue dozens of undos.
      if (!event.repeat) {
        this.command(kind);
      }
    }
  };

  getPaletteContext = (): { repoId: number; repoName: string; actions: PaletteRepoActions } | null => {
    const { session, extras } = this.deps;
    const opened = session.opened;
    if (!opened || !session.status) {
      return null;
    }
    return {
      repoId: opened.id,
      repoName: repoName(opened.root),
      actions: {
        branches: extras.branchData?.local ?? [],
        canFetch: this.can.fetch,
        canPull: this.can.pull,
        canPush: this.can.push,
        canStash: this.can.stash,
        canUndo: this.can.undo,
        canRedo: this.can.redo,
        canNewBranch: this.can.newBranch,
        canFind: this.can.find,
        canBranchOps: !this.busy && !this.conflicted,
        onfetch: this.runFetch,
        onpull: this.runPull,
        onpush: this.runPush,
        onstash: this.runStash,
        onundo: this.runUndo,
        onredo: this.runRedo,
        onnewbranch: () => this.command("newBranch"),
        onfind: () => this.command("find"),
        onsidebar: this.can.sidebar ? this.toggleSidebar : undefined,
        oncheckout: this.guardedCheckout,
        onmerge: this.openMerge,
        onrebase: this.openRebase,
        ondeletebranch: this.deleteBranch,
        onoplog: this.toggleOpLog,
        oncreatetag: this.openTagCreate,
        onoptimizegraph: this.optimizeCommitGraph,
        onlfsdownloads: () => {
          this.ask = { kind: "lfs" };
        },
        launch: launchItems(opened.root, null, this.reportError),
        oncompare: () =>
          this.openCompare(
            this.currentPoint(),
            extras.currentBranch?.upstream ? compareRev(extras.currentBranch.upstream) : WORKING_COPY,
          ),
      },
    };
  };
}

const KEY = Symbol("repo-actions");

export function setRepoActions(actions: RepoActions) {
  setContext(KEY, actions);
}

export function getRepoActions(): RepoActions | undefined {
  return getContext<RepoActions | undefined>(KEY);
}
