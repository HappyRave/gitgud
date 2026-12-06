<script lang="ts">
  import { onDestroy, onMount, tick, untrack } from "svelte";
  import {
    backgroundRefresh,
    prefetchUpstreamLfs,
    checkout,
    checkoutOption,
    checkoutOptions,
    checkoutRemote,
    cherryPick,
    commit,
    createBranch,
    deleteBranch,
    deleteRemoteBranch,
    discard,
    discardHunk,
    discardLines,
    fetchRemotes,
    gitInfo,
    hunkHeader,
    lfsInfo,
    lfsLock,
    lfsPartialPlan,
    lfsPartialUpdate,
    lfsLocks,
    lfsUnlock,
    merge,
    onOverlapChanged,
    onRepoChanged,
    onTaskProgress,
    onUnityScenes,
    openExternalUrl,
    previewRows,
    prUrl,
    pull,
    push,
    rebase,
    redo,
    renameBranch,
    resetRepo,
    restoreFiles,
    restoreTo,
    revertCommit,
    setUpstream,
    setWindowTitle,
    stage,
    stageHunk,
    stageLines,
    stashApply,
    stashDrop,
    stashPop,
    stashSave,
    undo,
    unstage,
    unstageHunk,
    unstageLines,
    type Branches,
    type BranchStack,
    type CommitOptions,
    type Hunk,
    type LfsInfo,
    type LfsLock,
    type LineSelect,
    type MetaIssue,
    type CheckoutOption,
    type Opened,
    type OpEntry,
    type OpLogStats,
    type ProposalSummary,
    type PartialState,
    type PullStrategy,
    type SceneShare,
    type RepoState,
    type ReflogEntry,
    type ResetMode,
    type Row,
    type Side,
    type Status,
    type TagInfo,
    type UnityInfo,
    type WorktreeInfo,
  } from "$lib/api";
  import {
    aiDraftCommitMessage,
    branchStacks,
    createTag,
    deleteRemoteTag,
    deleteTag,
    lfsFollowCheck,
    opLogPrune,
    opLogStats,
    outsideReflog,
    proposalApprove,
    proposalReject,
    proposalRequestChanges,
    proposalsList,
    proposeFromWorktree,
    pushTag,
    restack,
    staleOriginCommits,
    tags,
    unityCheckOpenAssets,
    unityConfigureSmartMerge,
    unityInfo,
    unityMetaIssues,
    unityRemergeConflicts,
    worktreesList,
    writeCommitGraph,
    graphRowOf,
    takeVersion,
    type ComparePoint,
    type OverlapFile,
  } from "$lib/api";
  import OverlapHeadsUp from "$lib/components/OverlapHeadsUp.svelte";
  import LfsHeadsUp from "$lib/components/LfsHeadsUp.svelte";
  import { LfsFollow, followedNotice } from "$lib/lfs/follow.svelte";
  import { withScene } from "$lib/lfs/partial";
  import CompareView from "$lib/components/CompareView.svelte";
  import Icon from "$lib/components/Icon.svelte";
  import { launchItems } from "$lib/launch";
  import { listenWhileMounted } from "$lib/listen";
  import { rev as compareRev, WORKING_COPY } from "$lib/compare/tree";
  import type { PaletteRepoActions } from "$lib/components/CommandPalette.svelte";
  import ConflictView from "$lib/components/ConflictView.svelte";
  import ContextMenu, { type MenuItem } from "$lib/components/ContextMenu.svelte";
  import { checkoutLabel, checkoutTarget } from "$lib/graph/checkout";
  import DetailPane, { detailCommit, type Detail } from "$lib/components/DetailPane.svelte";
  import ErrorBanner from "$lib/components/ErrorBanner.svelte";
  import FindBar, { type FindHits } from "$lib/components/FindBar.svelte";
  import Graph from "$lib/components/Graph.svelte";
  import GraphOrderToggle from "$lib/components/GraphOrderToggle.svelte";
  import MergeBanner from "$lib/components/MergeBanner.svelte";
  import OpLogPanel from "$lib/components/OpLogPanel.svelte";
  import PlanDone from "$lib/components/PlanDone.svelte";
  import PlanEditor from "$lib/components/PlanEditor.svelte";
  import RebaseBanner from "$lib/components/RebaseBanner.svelte";
  import RepoDialogs, { type Ask, type AskOf, type DialogActions, type PushOptions } from "$lib/components/RepoDialogs.svelte";
  import RepoToolbar from "$lib/components/RepoToolbar.svelte";
  import SequencerBanner from "$lib/components/SequencerBanner.svelte";
  import Sidebar from "$lib/components/Sidebar.svelte";
  import Splitter from "$lib/components/Splitter.svelte";
  import StatusStrip from "$lib/components/StatusStrip.svelte";
  import WorkingCopy from "$lib/components/WorkingCopy.svelte";
  import {
    inTextField,
    isFetchKey,
    isFindKey,
    isNewBranchKey,
    isPullKey,
    isPushKey,
    isSplitKey,
    isSidebarKey,
    opLogKey,
    paneKey,
  } from "$lib/keys";
  import { foldsDiff, settleLayout, type BodyLayout } from "$lib/windowFit";
  import { windowSize } from "$lib/windowSize.svelte";
  import { LayoutMorph } from "$lib/layoutMorph";
  import { morphOnChange } from "$lib/morphOnChange.svelte";
  import { ReactiveHold } from "$lib/hold.svelte";
  import { FOLD_MS, foldBack, foldEase, foldX, reducedMotion } from "$lib/motion";
  import { fade, slide } from "svelte/transition";
  import { Conflicts } from "$lib/merge/conflicts.svelte";
  import type { FixId } from "$lib/errors";
  import { OverlapWatch } from "$lib/overlap/watch.svelte";
  import { HistoryEdits, isTip } from "$lib/plan/edits.svelte";
  import { graphOrderOp, prefs, setPaneSize, toggleSplit } from "$lib/prefs.svelte";
  import { setRepoProgress } from "$lib/repo/activity";
  import { RepoSession } from "$lib/repo/session.svelte";
  import { repoName } from "$lib/text";
  import { age } from "$lib/time";

  let {
    path,
    active = true,
    suspended = false,
    git,
    onopenother,
    onshowclone,
    onstatuschange,
    onopenfail,
    onopensettings,
  }: {
    path: string;
    active?: boolean;
    suspended?: boolean;
    git: ReturnType<typeof gitInfo>;
    onopenother: () => void;
    onshowclone?: () => void;
    onstatuschange?: (dirtyCount: number) => void;
    onopenfail?: (message: string) => void;
    onopensettings?: () => void;
  } = $props();

  let rootEl = $state<HTMLElement | null>(null);
  let bodyEl = $state<HTMLElement | null>(null);
  let inspEl = $state<HTMLElement | null>(null);
  let dragStartSidebar = 210;
  let dragStartInspector = 420;
  let dragStartHistory = 300;

  let layout = $state<BodyLayout>(settleLayout(null, windowSize.width, windowSize.height));
  $effect.pre(() => {
    const prev = untrack(() => layout);
    layout = settleLayout(prev, windowSize.width, windowSize.height);
  });
  /** The sidebar drawer of a narrow window. */
  let sideOpen = $state(false);
  /** The pane a narrow, short window shows. */
  let shownPane = $state<"history" | "inspector">("history");

  // R15: the panes glide from one layout to the next, and between History and Changes.
  const morph = new LayoutMorph({
    container: () => bodyEl,
    items: () => {
      const side = bodyEl?.querySelector<HTMLElement>(":scope > .contents > .side");
      const center = bodyEl?.querySelector<HTMLElement>(":scope > .center");
      return [
        ...(side ? [{ el: side, off: "left" as const }] : []),
        ...(center ? [{ el: center, off: "above" as const }] : []),
        ...(inspEl ? [{ el: inspEl, off: "below" as const }] : []),
      ];
    },
    hide: () => [...(bodyEl?.querySelectorAll<HTMLElement>(":scope > .splitter") ?? [])],
  });
  const slideMs = () => (reducedMotion() ? 0 : FOLD_MS);

  let centerW = $state(1000);
  let finding = $state(false);
  const centerFolds = {
    ct: new ReactiveHold(440, () => centerW),
    order: new ReactiveHold(340, () => centerW),
  };
  // An open find bar wants the room: the header sheds earlier, then the find bar's arrows, then the title.
  const findFolds = {
    ct: new ReactiveHold(560, () => centerW),
    order: new ReactiveHold(470, () => centerW),
    nav: new ReactiveHold(390, () => centerW),
    title: new ReactiveHold(320, () => centerW),
  };
  const ctOff = $derived(finding ? findFolds.ct.value : centerFolds.ct.value);
  const orderOff = $derived(finding ? findFolds.order.value : centerFolds.order.value);
  const findCompact = $derived(finding && findFolds.nav.value);
  const titleOff = $derived(finding && findFolds.title.value);
  /** The History header's width, and its pieces' natural widths (measured inside their fold clips). */
  let phW = $state(0);
  const headW = $state({ title: 0, ct: 0, order: 0 });
  const FIND_MAX = 440;
  const HEAD_GAP = 8;
  const HEAD_PAD = 20;
  /** The open find bar's width once the header's folds settle: what is left after the pieces that stay. */
  const findW = $derived.by(() => {
    const kept = (off: boolean, w: number) => (off ? 0 : w + HEAD_GAP);
    const left = kept(titleOff, headW.title) + kept(ctOff, headW.ct) + kept(orderOff, headW.order);
    return Math.max(0, Math.min(FIND_MAX, phW - HEAD_PAD - left));
  });
  // A closing find bar keeps the width it had, so its content doesn't shift while it folds away.
  let closingFindW = $state(0);
  $effect.pre(() => {
    if (finding) {
      closingFindW = findW;
    }
  });
  const findWShown = $derived(finding ? findW : closingFindW);
  /** The control eases only while opening, closing or a header piece folds; in a live resize it follows the edge. */
  let findEasing = $state(false);
  /** Closing find plays the opening backwards: the control and the header pieces coming back run `foldBack`. */
  let findBack = $state(false);
  let wasFinding = false;
  // Before the DOM update, so the transition is on when the width changes.
  $effect.pre(() => {
    void [titleOff, ctOff, orderOff];
    findBack = wasFinding && !finding;
    wasFinding = finding;
    findEasing = true;
    const timer = setTimeout(() => (findEasing = findBack = false), FOLD_MS + 40);
    return () => clearTimeout(timer);
  });
  const headFold = () => ({ easing: findBack ? foldBack : foldEase });
  const fadeMs = () => (reducedMotion() ? 0 : 120);
  // Closing plays opening backwards: the field stays while the control narrows, then swaps for the button.
  const lateFade = () => ({ duration: fadeMs(), delay: reducedMotion() ? 0 : FOLD_MS - fadeMs() });

  $effect(() => {
    if (layout === "full") {
      sideOpen = false;
    }
  });

  /** A sidebar pick that opens something in the inspector closes the drawer, as a menu would, and a one-pane window shows it. */
  function fromDrawer<A extends unknown[]>(run: (...args: A) => void) {
    return (...args: A) => {
      sideOpen = false;
      shownPane = "inspector";
      run(...args);
    };
  }

  function measuredHistoryH(): number {
    return prefs.panes.stackHistoryHeight ?? (Math.round(bodyEl?.querySelector<HTMLElement>(".center")?.getBoundingClientRect().height || 0) || 300);
  }

  function clampHistory(h: number): number {
    const bodyH = bodyEl?.clientHeight || 600;
    return Math.max(80, Math.min(Math.max(80, bodyH - 160), Math.round(h)));
  }

  function measuredSidebarW(): number {
    return prefs.panes.sidebarWidth ?? (Math.round(bodyEl?.querySelector<HTMLElement>(".side")?.getBoundingClientRect().width || 0) || 210);
  }

  function measuredInspectorW(): number {
    return prefs.panes.inspectorWidth ?? (Math.round(inspEl?.getBoundingClientRect().width || 0) || 420);
  }

  function clampSidebar(w: number): number {
    const bodyW = bodyEl?.clientWidth || 1280;
    const inspW = conflicted ? 0 : measuredInspectorW();
    const maxW = Math.min(440, Math.max(150, bodyW - inspW - 260));
    return Math.max(150, Math.min(maxW, Math.round(w)));
  }

  function clampInspector(w: number): number {
    const bodyW = bodyEl?.clientWidth || 1280;
    const maxW = Math.max(300, bodyW - (layout === "full" ? measuredSidebarW() : 0) - 260);
    return Math.max(300, Math.min(maxW, Math.round(w)));
  }

  const session = new RepoSession({ before: beforeShow, after: afterShow });
  const conflicts = new Conflicts(session);
  const edits = new HistoryEdits(session, {
    currentBranch: () => currentBranch,
    closeDetail,
    focusGraph: () => tick().then(() => graph?.focus()),
  });
  const watch = new OverlapWatch();
  const follow = new LfsFollow();
  setRepoProgress({
    activity: (label, run) => session.activity(label, run),
    runLfs: (run) => session.runNetwork("lfs", run),
  });

  const opened = $derived(session.opened);
  /** The open repo's id: a primitive, so effects keyed on it don't re-run on every status read. */
  const repoId = $derived(session.id);
  const status = $derived(session.status);
  const merging = $derived(session.merging);
  const rebasing = $derived(session.rebasing);
  const sequencer = $derived(session.sequencer);
  /** Bumped on every status read, so the shown diff reloads with it. */
  const revision = $derived(session.revision);
  const refsRevision = $derived(session.refsRevision);
  const fetching = $derived(session.fetching);
  const pulling = $derived(fetching?.op === "pull");
  const busy = $derived(session.busy || pulling);
  const stripBusy = $derived(
    session.loading || session.busy || !!session.rebuilding || session.refreshing || !!session.activeActivity,
  );
  const stripWorking = $derived(
    session.loading
      ? "Opening repository…"
      : session.busy
        ? session.working
        : session.rebuilding
          ? session.rebuilding
          : session.refreshing
            ? "Refreshing repository…"
            : (session.activeActivity ?? session.working),
  );
  /** A stopped merge, rebase step or cherry-pick: the conflict view replaces graph and inspector. */
  const conflicted = $derived(conflicts.view);
  const planning = $derived(edits.planning);

  /** What the inspector shows instead of the working copy. */
  let detail = $state<Detail | null>(null);
  let selectedRow = $state<number | null>(null);
  /** The commit the inspector is about, also where "New branch / tag here" start. */
  const selectedCommit = $derived(detailCommit(detail));

  function closeDetail() {
    detail = null;
    selectedRow = null;
  }

  /** The working-copy file whose diff is shown. */
  let selectedFile = $state<{ path: string; side: Side } | null>(null);

  /** "Commit, then pull": the next commit pulls. */
  let pullAfterCommit = $state(false);

  /** The open compare view (R12-B); `key` remounts it for a new pair. */
  let comparing = $state<{ a: ComparePoint; b: ComparePoint; key: number } | null>(null);
  morphOnChange(morph, () => (!active || conflicted || comparing ? null : `${layout}|${layout === "switch" ? shownPane : ""}`));
  let compareKey = 0;

  function openCompare(a: ComparePoint, b: ComparePoint) {
    rowMenu = null;
    comparing = { a, b, key: ++compareKey };
  }

  const rowPoint = (row: Row): ComparePoint => (row.wip ? WORKING_COPY : compareRev(row.id));

  function takeFromCompare(rev: string, path: string) {
    write((id) => takeVersion(id, rev, path), `Took ${path} from ${rev} · Ctrl+Z undoes it`, `Taking ${path} from ${rev}…`);
  }

  /** The checked-out branch, else HEAD: the other side of every "Compare with current". */
  const currentPoint = (): ComparePoint => compareRev(currentBranch?.name ?? "HEAD");

  let rowMenu = $state<{ row: Row; x: number; y: number } | null>(null);
  /** A double-click's choices when a commit can be checked out more than one way. */
  let checkoutMenu = $state<{ x: number; y: number; items: MenuItem[] } | null>(null);
  /** The dialog shown over the tab, if any. */
  let ask = $state<Ask | null>(null);
  let unityState = $state.raw<UnityInfo | null>(null);
  let metaIssues = $state.raw<MetaIssue[]>([]);
  let lfs = $state.raw<LfsInfo | null>(null);
  const locksSupported = $derived(lfs?.supportsLocks ?? false);
  let locks = $state.raw<LfsLock[]>([]);
  let refreshingLocks = $state(false);
  let opLogBump = $state(0);
  let tagList = $state.raw<TagInfo[]>([]);
  let stackList = $state.raw<BranchStack[]>([]);
  let proposalList = $state.raw<ProposalSummary[]>([]);
  let worktreeList = $state.raw<WorktreeInfo[]>([]);
  const linkedWorktrees = $derived(worktreeList.filter((w) => !w.isMain));
  let staleOriginIds = $state.raw<ReadonlySet<string>>(new Set());
  const activeProposals = $derived(
    proposalList.filter((p) => p.status === "pending" || p.status === "changesRequested"),
  );
  const currentProposal = $derived.by(() => {
    const d = detail;
    return d?.kind === "proposal" ? (proposalList.find((p) => p.id === d.id) ?? null) : null;
  });
  let opStats = $state.raw<OpLogStats | null>(null);
  let reflogEntries = $state.raw<ReflogEntry[]>([]);
  const dialogOpen = $derived(!!ask || !!rowMenu || !!checkoutMenu);
  const tabSuspended = $derived(!active || suspended || dialogOpen);

  const branchName = $derived(
    !status ? "" : status.head.kind === "detached" ? status.head.id.slice(0, 7) : status.head.name,
  );
  let branchData = $state.raw<Branches | null>(null);
  const currentBranch = $derived(branchData?.local.find((b) => b.current) ?? null);

  /**
   * What the toolbar, the keys and the palette may run now: one rule per command, the strictest
   * any of them had. Undo / redo are the exception (Max, 2026-11-30): they queue while busy, and
   * with nothing to undo git's reason shows in the banner.
   */
  const can = $derived({
    fetch: !!opened && !fetching,
    pull: !!opened && !fetching && !busy && !conflicted && !planning && !!currentBranch?.upstream,
    push: !!opened && !fetching && !busy && !conflicted && !planning && status?.head.kind === "branch",
    stash: !!opened && !busy && !conflicted && !planning && !!status?.entries.length,
    undo: !!opened && !planning && !pulling,
    redo: !!opened && !planning && !pulling,
    newBranch: !!opened && !conflicted && !planning,
    find: !!opened && !conflicted && !comparing,
    sidebar: !!opened && layout !== "full",
  });

  type Command = keyof typeof can;

  const commands: Record<Command, () => void> = {
    fetch: () => startFetch(),
    pull: () => startPull("auto", false),
    push: () => (ask = { kind: "push", initialForce: false }),
    stash: () => (ask = { kind: "stash" }),
    undo: () => revert("undo"),
    redo: () => revert("redo"),
    newBranch: () => (ask = newBranchHere()),
    find: () => {
      finding = true;
      tick().then(() => findBar?.focus());
    },
    sidebar: () => (sideOpen = !sideOpen),
  };

  function command(name: Command) {
    if (can[name]) {
      commands[name]();
    }
  }

  const commandKeys: [(event: KeyboardEvent) => boolean, Command][] = [
    [isFetchKey, "fetch"],
    [isPullKey, "pull"],
    [isPushKey, "push"],
    [isNewBranchKey, "newBranch"],
    [isFindKey, "find"],
    [isSidebarKey, "sidebar"],
  ];

  /**
   * The revision the slower reads (Unity, LFS, tags, stacks, proposals, worktrees, branches, the
   * overlap radar) follow: the visible tab's only, once status reads settle for 250 ms. A hidden
   * tab catches up when it is shown.
   */
  let extrasRevision = $state(0);
  let extrasRefsRevision = $state(0);
  let overlapBump = $state(0);

  $effect.pre(() => {
    const rev = revision;
    if (!active) {
      return;
    }
    if (extrasRevision === 0) {
      extrasRevision = rev;
      return;
    }
    const timer = setTimeout(() => (extrasRevision = rev), 250);
    return () => clearTimeout(timer);
  });

  $effect.pre(() => {
    const rev = refsRevision;
    if (!active) {
      return;
    }
    if (extrasRefsRevision === 0) {
      extrasRefsRevision = rev;
      return;
    }
    const timer = setTimeout(() => (extrasRefsRevision = rev), 250);
    return () => clearTimeout(timer);
  });

  $effect(() => {
    const id = repoId;
    if (id === null || extrasRefsRevision === 0) {
      return;
    }
    let stale = false;
    const take = <T,>(what: string, load: Promise<T>, apply: (value: T) => void) =>
      load.then(
        (value) => {
          if (!stale) {
            apply(value);
          }
        },
        (err) => console.error(`${what}:`, err),
      );
    take("unity info", unityInfo(id), (u) => {
      unityState = u;
      if (!u.isUnity) {
        metaIssues = [];
      }
    });
    take("lfs info", lfsInfo(id), (info) => (lfs = info));
    take("tags", tags(id), (list) => (tagList = list));
    take("branch stacks", branchStacks(id), (list) => (stackList = list));
    take("worktrees", worktreesList(id), (list) => (worktreeList = list));
    return () => {
      stale = true;
    };
  });

  $effect(() => {
    const id = repoId;
    if (id === null || extrasRevision === 0) {
      return;
    }
    let stale = false;
    proposalsList(id).then(
      (list) => {
        if (!stale) {
          proposalList = list;
        }
      },
      (err) => console.error("proposals:", err),
    );
    if (unityState?.isUnity) {
      unityMetaIssues(id).then(
        (m) => {
          if (!stale) {
            metaIssues = m;
          }
        },
        (err) => console.error("unity meta issues:", err),
      );
    }
    return () => {
      stale = true;
    };
  });

  function refreshLocks(id: number) {
    refreshingLocks = true;
    const req = lfsLocks(id);
    void session.activity("Checking LFS locks…", () => req).catch(() => {});
    req
      .then(
        (list) => {
          if (session.current(id)) {
            locks = list;
          }
        },
        (err) => console.error("lfs locks:", err),
      )
      .finally(() => {
        if (session.current(id)) {
          refreshingLocks = false;
        }
      });
  }

  $effect(() => {
    const id = repoId;
    const pushed = edits.done?.pushed;
    if (id === null || !pushed) {
      staleOriginIds = new Set();
      return;
    }
    let stale = false;
    staleOriginCommits(id, pushed)
      .then((ids) => {
        if (!stale && session.current(id) && edits.done?.pushed === pushed) {
          staleOriginIds = new Set(ids);
        }
      })
      .catch(() => {
        if (!stale) {
          staleOriginIds = new Set();
        }
      });
    return () => {
      stale = true;
    };
  });

  $effect(() => {
    void opLogBump;
    if (!active || !opened || inspector !== "oplog") {
      return;
    }
    const id = opened.id;
    const rev = revision;
    let stale = false;
    opLogStats(id)
      .then((s) => {
        if (!stale && session.current(id) && session.revision === rev) {
          opStats = s;
        }
      })
      .catch((err) => console.error("op log stats:", err));
    outsideReflog(id, 50)
      .then((r) => {
        if (!stale && session.current(id) && session.revision === rev) {
          reflogEntries = r;
        }
      })
      .catch((err) => console.error("outside reflog:", err));
    return () => {
      stale = true;
    };
  });

  // Locks ask the server (`git lfs locks --verify`): once per repo, then after lock / unlock / push
  // and the background fetch, never on every status read.
  $effect(() => {
    const id = repoId;
    if (id === null || !locksSupported) {
      locks = [];
      return;
    }
    refreshLocks(id);
  });

  $effect(() => {
    const id = repoId;
    if (!active || id === null) {
      return;
    }
    // Every 2 min for the active tab (R11 Q3, Max: "2 minutes"), so the overlap radar is fresh.
    const timer = setInterval(() => {
      if (active && session.current(id) && !session.fetching && !conflicted && !session.busy) {
        checkLfsFollow(id);
        backgroundRefresh(id, 110)
          .then((ok) => {
            if (ok && session.current(id)) {
              session.outsideChange(id);
              if (locksSupported) {
                refreshLocks(id);
              }
            }
            // After the fetch has shown: downloading LFS files can take minutes.
            if (ok && prefs.lfsPrefetch) {
              prefetchUpstreamLfs(id).catch((err) => console.error("LFS prefetch:", err));
            }
          })
          .catch((err) => console.error("background refresh:", err));
      }
    }, 120_000);
    return () => clearInterval(timer);
  });

  // The overlap radar, read again after the visible tab's status reads (refresh, fetch, outside edit).
  $effect(() => {
    const id = repoId;
    void overlapBump;
    if (id === null || extrasRevision === 0) {
      return;
    }
    return watch.schedule(id, () => session.opened?.root ?? null);
  });

  // R17: a partial repo follows its scenes after every HEAD move or edit; a scene opened in Unity
  // comes as `unity-scenes` (Unity writes only under the ignored Library/), else on the 2-min tick.
  $effect(() => {
    const id = repoId;
    if (id === null || extrasRevision === 0) {
      return;
    }
    return checkLfsFollow(id);
  });

  function checkLfsFollow(id: number) {
    return follow.check(
      id,
      () => session.opened?.root ?? null,
      (limit) => {
        if (!session.fetching && !conflicted) {
          return followLfs(null, limit);
        }
        return false;
      },
      (repo) => session.activity("Checking LFS scenes…", () => lfsFollowCheck(repo)),
    );
  }

  /** Downloads what the followed scenes miss (with `state` saved first, when given). */
  function followLfs(state: PartialState | null, limit: number | null) {
    return session.network("lfs", async (id) => {
      const followed = await lfsPartialUpdate(id, state, limit);
      if (!session.current(id)) {
        return null;
      }
      follow.dismissWaiting();
      follow.pulled(followed);
      return followedNotice(followed) ?? "LFS files are up to date";
    });
  }

  function followScene(scene: SceneShare) {
    follow.dismissOffer();
    return session.network("lfs", async (id) => {
      const plan = await lfsPartialPlan(id, null);
      const followed = await lfsPartialUpdate(id, withScene(plan.state, scene.path, true), null);
      return session.current(id) ? (followedNotice(followed) ?? `Following ${scene.path}`) : null;
    });
  }

  function commitThenPull() {
    pullAfterCommit = true;
    watch.dismiss();
    inspector = "working";
    closeDetail();
    edits.done = null;
    tick().then(() => workingCopy?.focusCommit());
  }

  async function seeTheirChange(file: OverlapFile) {
    if (!opened) {
      return;
    }
    const id = opened.id;
    try {
      const row = await graphRowOf(id, file.newestCommit);
      if (session.current(id) && row != null) {
        graph?.reveal(row);
      }
    } catch (err) {
      session.error = String(err);
    }
  }

  const windowTitle = $derived(opened ? `${repoName(opened.root)} · ${opened.root} — gitgud` : "gitgud");

  $effect(() => {
    if (active) {
      setWindowTitle(windowTitle).catch((err) => console.error("window title:", err));
    }
  });

  const upstreamLine = $derived.by(() => {
    if (!currentBranch?.upstream) {
      return null;
    }
    const { ahead, behind, upstream } = currentBranch;
    const where = ahead || behind ? `↑${ahead} ↓${behind} against ${upstream}` : `Up to date with ${upstream}`;
    const fetched = branchData?.fetched;
    return `${where} · ${fetched ? `fetched ${age(fetched) === "now" ? "just now" : `${age(fetched)} ago`}` : "never fetched"}`;
  });

  let graph = $state<ReturnType<typeof Graph> | null>(null);
  let findBar = $state<ReturnType<typeof FindBar> | null>(null);
  let findHits = $state<FindHits | null>(null);
  let workingCopy = $state<ReturnType<typeof WorkingCopy> | null>(null);

  /** What a new state read does to this tab's selection and merge picks; the session still holds the old one. */
  function beforeShow(next: Opened, state: RepoState) {
    const prev = session.opened;
    if (next.id !== prev?.id) {
      closeDetail();
    } else if (next.graphVersion !== prev.graphVersion) {
      keepDetail(next.id);
    }
    if (next.id !== prev?.id || (selectedFile && !hasSide(state.status, selectedFile.path, selectedFile.side))) {
      selectedFile = null;
    }
    conflicts.beforeShow(next, state);
  }

  function afterShow(_next: Opened, state: RepoState) {
    if (extrasRevision === 0 && active) {
      // The visible tab's first read: the side panes load at once, not after the settle delay.
      extrasRevision = session.revision;
    }
    if (extrasRefsRevision === 0 && active) {
      extrasRefsRevision = session.refsRevision;
    }
    onstatuschange?.(state.status.entries.length);
  }

  /**
   * The graph was rebuilt (a fetch, a write, an outside change): the open commit stays open
   * and selected in the new graph, unless it is gone. Stash and proposal rows may have moved.
   */
  function keepDetail(id: number) {
    selectedRow = null;
    if (detail?.kind === "stash" || detail?.kind === "proposal") {
      detail = null;
    }
    const commitId = selectedCommit;
    if (!commitId) {
      return;
    }
    graphRowOf(id, commitId).then(
      (row) => {
        if (selectedCommit !== commitId) {
          return;
        }
        if (row != null) {
          selectedRow = row;
        } else {
          closeDetail();
        }
      },
      (err) => {
        if (selectedCommit !== commitId || !session.current(id)) {
          return;
        }
        console.error("find the open commit:", err);
        closeDetail();
      },
    );
  }

  function hasSide(s: Status, filePath: string, side: Side) {
    const entry = s.entries.find((e) => e.path === filePath);
    return side === "staged" ? !!entry?.index : !!entry && (!!entry.worktree || entry.kind === "untracked");
  }

  function write(run: (id: number) => Promise<Opened>, done: string | undefined, label: string): Promise<boolean> {
    return session.write(run, done, label);
  }

  function writeStatus(run: (id: number) => Promise<Opened>, done: string | undefined, label: string): Promise<boolean> {
    return session.writeStatus(run, done, label);
  }

  let guardSeq = 0;
  async function guardAssets(label: string, range: string, run: () => void) {
    if (!opened || !unityState?.isUnity || !unityState.editorOpen) {
      run();
      return;
    }
    const id = opened.id;
    const mine = ++guardSeq;
    try {
      const touches = await session.activity("Checking open Unity assets…", () => unityCheckOpenAssets(id, range));
      if (mine !== guardSeq || !session.current(id)) {
        return;
      }
      if (touches) {
        ask = { kind: "openAssets", label, run };
        return;
      }
    } catch (err) {
      if (mine !== guardSeq || !session.current(id)) {
        return;
      }
      console.error("check open Unity assets:", err);
    }
    run();
  }

  function guardedCheckout(branch: string) {
    guardAssets(`Check out ${branch}`, `HEAD..${branch}`, () =>
      write((id) => checkout(id, branch), undefined, `Checking out ${branch}…`),
    );
  }

  function runCheckout(option: CheckoutOption) {
    if (option.kind === "track" && option.taken) {
      ask = { kind: "branch", mode: "checkoutRemote", remoteBranch: option.remote };
      return;
    }
    const { name, rev } = checkoutTarget(option);
    guardAssets(`Check out ${name}`, `HEAD..${rev}`, () =>
      write((id) => checkoutOption(id, option), `Checked out ${name} · Ctrl+Z undoes it`, `Checking out ${name}…`),
    );
  }

  let checkoutSeq = 0;
  /** A double-click on a commit (spec: local branch, else remote's local branch, else detached). */
  async function checkoutRow(row: Row, x: number, y: number) {
    if (!opened || busy || conflicted) {
      return;
    }
    const id = opened.id;
    const mine = ++checkoutSeq;
    let options: CheckoutOption[];
    try {
      options = await session.activity("Loading checkout options…", () => checkoutOptions(id, row.id));
    } catch (err) {
      if (mine === checkoutSeq && session.current(id)) {
        session.error = String(err);
      }
      return;
    }
    if (mine !== checkoutSeq || !session.current(id) || busy || conflicted) {
      return;
    }
    if (options.length === 1) {
      runCheckout(options[0]);
    } else if (options.length > 1) {
      checkoutMenu = { x, y, items: options.map((o) => ({ label: checkoutLabel(o), run: () => runCheckout(o) })) };
    }
  }

  function onLockFile(filePath: string) {
    return session.task(`Locking ${filePath}…`, async (id) => {
      await lfsLock(id, filePath);
      refreshLocks(id);
      return `Locked ${filePath}`;
    });
  }

  function onUnlockFile(filePath: string, force = false) {
    return session.task(`Unlocking ${filePath}…`, async (id) => {
      await lfsUnlock(id, filePath, force);
      refreshLocks(id);
      return `Unlocked ${filePath}`;
    });
  }

  function setupAndRemergeUnity() {
    return session.task("Re-merging Unity files…", async (id) => {
      unityState = await unityConfigureSmartMerge(id, null);
      await session.present(await unityRemergeConflicts(id));
      return "Configured Smart Merge and re-merged Unity files";
    });
  }

  const partLabel = { stage: "Staging", unstage: "Unstaging", discard: "Discarding" };

  const files = (paths: string[]) => (paths.length === 1 ? paths[0] : `${paths.length} files`);

  function stashWrite(kind: "apply" | "pop" | "drop", idx: number) {
    const run = { apply: stashApply, pop: stashPop, drop: stashDrop }[kind];
    const [doing, done] = { apply: ["Applying", "Applied"], pop: ["Popping", "Popped"], drop: ["Dropping", "Dropped"] }[kind];
    return write((id) => run(id, idx), `${done} stash@{${idx}} · Ctrl+Z undoes it`, `${doing} stash@{${idx}}…`);
  }

  function onHunk(filePath: string, action: "stage" | "unstage" | "discard", hunk: Hunk) {
    const header = hunkHeader(hunk);
    const run = { stage: stageHunk, unstage: unstageHunk, discard: discardHunk }[action];
    writeStatus((id) => run(id, filePath, header), undefined, `${partLabel[action]} hunk…`);
  }

  function onLines(filePath: string, action: "stage" | "unstage" | "discard", select: LineSelect) {
    const run = { stage: stageLines, unstage: unstageLines, discard: discardLines }[action];
    writeStatus((id) => run(id, filePath, select), undefined, `${partLabel[action]} lines…`);
  }

  function handleErrorFix(fix: FixId) {
    if (!opened) {
      return;
    }
    if (fix === "fetch" || fix === "fetchPrune") {
      startFetch(fix === "fetchPrune");
    } else if (fix === "pull") {
      startPull("auto", false);
    } else if (fix === "stash") {
      ask = { kind: "stash" };
    } else if (fix === "settings") {
      onopensettings?.();
    } else if (fix === "forcePush") {
      ask = { kind: "push", initialForce: true };
    } else if (fix === "abortMerge") {
      conflicts.abortMerge();
    }
  }

  /** A new branch at the selected commit, else at HEAD. */
  const newBranchHere = (): Ask => ({
    kind: "branch",
    mode: "create",
    at: selectedCommit,
    atLabel: selectedCommit ? selectedCommit.slice(0, 7) : null,
  });

  const newTagHere = (): Ask => ({
    kind: "tag",
    target: selectedCommit,
    targetLabel: selectedCommit ? selectedCommit.slice(0, 7) : null,
  });

  function toggleOpLog() {
    inspector = inspector === "oplog" ? "working" : "oplog";
    closeDetail();
  }

  export function getPaletteContext(): { repoId: number; repoName: string; actions: PaletteRepoActions } | null {
    if (!opened || !status) {
      return null;
    }
    const name = repoName(opened.root);
    return {
      repoId: opened.id,
      repoName: name,
      actions: {
        repoName: name,
        branches: branchData?.local ?? [],
        canFetch: can.fetch,
        canPull: can.pull,
        canPush: can.push,
        canStash: can.stash,
        canUndo: can.undo,
        canRedo: can.redo,
        canNewBranch: can.newBranch,
        canFind: can.find,
        canBranchOps: !busy && !conflicted,
        onfetch: () => command("fetch"),
        onpull: () => command("pull"),
        onpush: () => command("push"),
        onstash: () => command("stash"),
        onundo: () => command("undo"),
        onredo: () => command("redo"),
        onnewbranch: () => command("newBranch"),
        onfind: () => command("find"),
        onsidebar: can.sidebar ? () => command("sidebar") : undefined,
        oncheckout: (b) => guardedCheckout(b),
        onmerge: (b) => (ask = { kind: "merge", rev: b, label: b }),
        onrebase: (b) => (ask = { kind: "rebase", onto: b }),
        ondeletebranch: (b) => onDeleteBranch(b),
        onoplog: toggleOpLog,
        oncreatetag: () => (ask = newTagHere()),
        onoptimizegraph: optimizeCommitGraph,
        onlfsdownloads: () => (ask = { kind: "lfs" }),
        launch: launchItems(opened.root, null, (message) => (session.error = message)),
        oncompare: () =>
          openCompare(currentPoint(), currentBranch?.upstream ? compareRev(currentBranch.upstream) : WORKING_COPY),
      },
    };
  }

  function revert(kind: "undo" | "redo") {
    return session.task(kind === "undo" ? "Undoing…" : "Redoing…", async (id) => {
      const result = kind === "undo" ? await undo(id) : await redo(id);
      edits.done = null;
      await session.present(result.opened);
      return `${kind === "undo" ? "Undid" : "Redid"}: ${result.action}`;
    });
  }

  function startFetch(prune = false) {
    return session.network("fetch", async (id) => {
      const next = await fetchRemotes(id, prune);
      if (!session.current(id)) {
        return null;
      }
      await session.present(next);
      return "Fetched";
    });
  }

  const pulled = {
    upToDate: "Already up to date",
    fastForwarded: "Pulled (fast-forward) · Ctrl+Z undoes it",
    merged: "Pulled (merged) · Ctrl+Z undoes it",
    rebased: "Pulled (rebased) · Ctrl+Z undoes it",
    conflicts: "Pull stopped on conflicts",
  };

  function startPull(strategy: PullStrategy, remember: boolean) {
    return session.network("pull", async (id) => {
      const { opened: next, outcome, lfs: followed } = await pull(id, strategy, remember);
      if (!session.current(id)) {
        return null;
      }
      await session.present(next);
      if (outcome.kind === "diverged") {
        ask = { kind: "pull", ahead: outcome.ahead, behind: outcome.behind, upstream: outcome.upstream };
        return null;
      }
      const lfsLine = followed ? followedNotice(followed) : null;
      if (followed) {
        follow.pulled(followed);
      }
      return lfsLine ? `${pulled[outcome.kind]} · ${lfsLine}` : pulled[outcome.kind];
    });
  }

  function startPush(opts: PushOptions) {
    return session.network("push", async (id) => {
      const next = await push(id, opts.remote, opts.branch, opts.remoteBranch, opts.setUpstream, opts.forceWithLease);
      const unlockFailed: string[] = [];
      for (const path of opts.unlockPaths) {
        await lfsUnlock(id, path, false).catch((err) => {
          console.error(`unlock ${path} after push:`, err);
          unlockFailed.push(path);
        });
      }
      if (!session.current(id)) {
        return null;
      }
      await session.present(next);
      if (opts.unlockPaths.length > 0 && locksSupported) {
        refreshLocks(id);
      }
      if (unlockFailed.length > 0) {
        session.error = `Pushed, but failed to unlock LFS ${unlockFailed.length === 1 ? "file" : "files"}: ${unlockFailed.join(", ")}`;
      }
      const verb = opts.forceWithLease ? "Force-pushed" : "Pushed";
      return `${verb} ${opts.branch} to ${opts.remote}/${opts.remoteBranch}`;
    });
  }

  let inspector = $state<"working" | "oplog">("working");

  function restoreToEntry(entry: OpEntry) {
    return session.task("Restoring…", async (id) => {
      const result = await restoreTo(id, entry.id);
      await session.present(result.opened);
      return `Restored to before: ${result.action}`;
    });
  }

  async function startMerge(rev: string, label: string) {
    const into = branchName;
    guardAssets(`Merge ${label} into ${into}`, `HEAD...${rev}`, async () => {
      if ((await write((id) => merge(id, rev), undefined, `Merging ${label} into ${into}…`)) && !session.merging) {
        session.notice = `Merged ${label} into ${into}`;
      }
    });
  }

  /** Merging a commit from the history into the checked-out branch: by its branches, else by id. */
  function mergeItems(row: Row): MenuItem[] {
    if (row.wip || row.stash != null || status?.head.kind !== "branch") {
      return [];
    }
    const disabled = busy || !!conflicted || !!merging || row.labels.some((l) => l.kind === "head" || (l.kind === "branch" && l.current));
    const into = branchName;
    const names = row.labels.flatMap((l) =>
      (l.kind === "branch" && !l.current) || l.kind === "remote" ? [l.name] : [],
    );
    if (names.length === 0) {
      return [
        {
          label: `Merge commit ${row.shortId} into ${into}…`,
          disabled,
          run: () => (ask = { kind: "merge", rev: row.id, label: `commit ${row.shortId}` }),
        },
      ];
    }
    return names.map((name) => ({
      label: `Merge ${name} into ${into}…`,
      disabled,
      run: () => (ask = { kind: "merge", rev: name, label: name }),
    }));
  }

  async function startRebase(onto: string) {
    const branch = branchName;
    guardAssets(`Rebase ${branch} onto ${onto}`, `${onto}...HEAD`, async () => {
      if ((await write((id) => rebase(id, onto), undefined, `Rebasing ${branch} onto ${onto}…`)) && !session.rebasing) {
        session.notice = `Rebased ${branch} onto ${onto} · Ctrl+Z undoes it`;
      }
    });
  }

  const editRow = (row: Row, edit: "reword" | "fixup" | "drop" | "plan") => edits.edit(row, edit, selectedRow);

  /** A commit's own actions: in its graph menu, and at the bottom of the commit view. */
  function commitActions(c: { id: string; shortId: string; subject: string }): { create: MenuItem[]; apply: MenuItem[] } {
    return {
      create: [
        {
          label: "New branch here…",
          hint: "Ctrl+B",
          disabled: busy,
          run: () => (ask = { kind: "branch", mode: "create", at: c.id, atLabel: `${c.shortId} "${c.subject}"` }),
        },
        {
          label: "New tag here…",
          disabled: busy,
          run: () => (ask = { kind: "tag", target: c.id, targetLabel: `${c.shortId} "${c.subject}"` }),
        },
      ],
      apply: [
        {
          label: "Cherry-pick…",
          disabled: busy || !!conflicted,
          run: () => (ask = { kind: "sequencer", op: "cherryPick", id: c.id, shortId: c.shortId, subject: c.subject }),
        },
        {
          label: "Revert commit…",
          disabled: busy || !!conflicted,
          run: () => (ask = { kind: "sequencer", op: "revert", id: c.id, shortId: c.shortId, subject: c.subject }),
        },
        {
          label: `Reset ${branchName || "branch"} to here…`,
          disabled: busy || status?.head.kind !== "branch",
          run: () => (ask = { kind: "reset", id: c.id, shortId: c.shortId, subject: c.subject }),
        },
      ],
    };
  }

  const menuItems = (row: Row, x: number, y: number): MenuItem[] => [
    { label: "Check out", hint: "Dbl-click", disabled: busy || !!conflicted, run: () => checkoutRow(row, x, y) },
    { label: "Edit history from here…", hint: "Shift+E", disabled: busy, run: () => editRow(row, "plan") },
    { label: isTip(row) ? "Reword" : "Reword…", hint: "R", disabled: busy, run: () => editRow(row, "reword") },
    { label: "Fixup into parent", hint: "F", disabled: busy, run: () => editRow(row, "fixup") },
    { label: "Drop", hint: "D", disabled: busy, run: () => editRow(row, "drop") },
    ...commitActions(row).create,
    ...mergeItems(row),
    ...commitActions(row).apply,
    {
      label: `Compare with ${currentBranch?.name ?? "HEAD"}`,
      hint: "Ctrl+click",
      run: () => openCompare(compareRev(row.id), currentPoint()),
    },
    { label: "Compare with working copy", run: () => openCompare(compareRev(row.id), WORKING_COPY) },
    { label: "Copy hash", hint: "Ctrl+C", run: () => copyHash(row) },
  ];

  function submitBranch(a: AskOf<"branch">, name: string, checkoutNew: boolean) {
    if (a.mode === "create") {
      write((id) => createBranch(id, name, a.at ?? null, checkoutNew), `Created ${name} · Ctrl+Z undoes it`, `Creating ${name}…`);
    } else if (a.mode === "rename" && a.currentName) {
      const from = a.currentName;
      write((id) => renameBranch(id, from, name), `Renamed ${from} to ${name} · Ctrl+Z undoes it`, `Renaming ${from}…`);
    } else if (a.mode === "checkoutRemote" && a.remoteBranch) {
      const remoteBranch = a.remoteBranch;
      write((id) => checkoutRemote(id, remoteBranch, name), `Checked out ${name} · Ctrl+Z undoes it`, `Checking out ${name}…`);
    }
  }

  function onDeleteTag(name: string) {
    return write((id) => deleteTag(id, name), `Deleted tag ${name}`, `Deleting tag ${name}…`);
  }

  function onPushTag(remote: string, name: string) {
    return session.task(`Pushing tag ${name} to ${remote}…`, async (id) => {
      await pushTag(id, remote, name);
      return `Pushed tag ${name} to ${remote}`;
    });
  }

  function onDeleteRemoteTag(remote: string, name: string) {
    return session.task(`Deleting tag ${name} on ${remote}…`, async (id) => {
      await deleteRemoteTag(id, remote, name);
      return `Deleted tag ${name} on ${remote}`;
    });
  }

  function pruneOpLog() {
    return session.task("Pruning op log…", async (id) => {
      opStats = await opLogPrune(id);
      opLogBump++;
      return "Pruned old op-log entries";
    });
  }

  function optimizeCommitGraph() {
    return session.task("Writing commit-graph cache…", async (id) => {
      await writeCommitGraph(id);
      return "Commit-graph cache updated";
    });
  }

  function inspectCommit(commitId: string) {
    inspector = "working";
    detail = { kind: "commit", id: commitId };
    if (!opened) {
      return;
    }
    const id = opened.id;
    // The graph scrolls to it and selects it too; a commit the graph doesn't show stays open unselected.
    graphRowOf(id, commitId).then(
      (row) => {
        if (row != null && session.current(id) && selectedCommit === commitId) {
          graph?.reveal(row);
        }
      },
      (err) => console.error("find the picked commit:", err),
    );
  }

  function openFileInspect(path: string, mode: "history" | "blame") {
    detail = { kind: "file", path, mode, rev: null, from: selectedCommit };
  }

  function showProposal(id: string) {
    edits.done = null;
    inspector = "working";
    detail = { kind: "proposal", id };
  }

  async function approveProposal(proposalId: string, message: string, selectedPaths: string[]) {
    const ok = await write(
      (id) => proposalApprove(id, proposalId, selectedPaths, message),
      "Proposal approved and committed · Ctrl+Z undoes it",
      "Committing proposal…",
    );
    if (ok) {
      detail = null;
    }
  }

  function requestProposalChanges(proposalId: string, comment: string) {
    return session.task("Requesting changes…", async (id) => {
      const updated = await proposalRequestChanges(id, proposalId, comment);
      proposalList = proposalList.map((p) => (p.id === updated.id ? updated : p));
      return "Requested changes on proposal";
    });
  }

  async function rejectProposals(proposalIds: string[]) {
    const n = proposalIds.length;
    const id = opened?.id ?? null;
    const ok = await write(
      (id) => proposalReject(id, proposalIds),
      n === 1 ? "Proposal rejected" : `${n} proposals rejected`,
      n === 1 ? "Rejecting proposal…" : `Rejecting ${n} proposals…`,
    );
    if (!ok && id !== null && session.current(id)) {
      // The ones before a failure are rejected already.
      try {
        const list = await proposalsList(id);
        if (session.current(id)) {
          proposalList = list;
        }
      } catch (err) {
        console.error("proposals refresh:", err);
      }
    } else if (ok && detail?.kind === "proposal" && proposalIds.includes(detail.id)) {
      detail = null;
    }
  }

  function runRestack(topBranch: string, onto: string) {
    return write(
      (id) => restack(id, topBranch, onto),
      `Restacked ${topBranch} onto ${onto} · Ctrl+Z undoes it`,
      `Restacking ${topBranch} onto ${onto}…`,
    );
  }

  function openStackPr(url: string) {
    openExternalUrl(url).catch((err) => (session.error = String(err)));
  }

  async function draftCommitMessage(): Promise<string | null> {
    if (!opened) {
      return null;
    }
    let drafted: string | null = null;
    await session.task("Drafting commit message…", async (id) => {
      drafted = await aiDraftCommitMessage(id);
    });
    return drafted;
  }

  function proposeWorktree(wt: WorktreeInfo) {
    return session.task(`Importing ${wt.branch ?? wt.path}…`, async (id) => {
      const created = await proposeFromWorktree(
        id,
        wt.path,
        `Worktree changes from ${wt.branch ?? "detached"}`,
        "Imported from linked agent worktree",
        "worktree",
      );
      proposalList = [created, ...proposalList.filter((p) => p.id !== created.id)];
      showProposal(created.id);
      worktreeList = await worktreesList(id).catch(() => worktreeList);
      return `Proposed changes from ${wt.branch ?? wt.path}`;
    });
  }

  async function onDeleteBranch(branch: string, remote?: string) {
    if (remote) {
      ask = { kind: "deleteBranch", type: "remote", branch, remote };
      return;
    }
    const ok = await write((id) => deleteBranch(id, branch, false), `Deleted ${branch} · Ctrl+Z undoes it`, `Deleting ${branch}…`);
    if (!ok && session.error?.includes("not fully merged")) {
      session.error = null;
      ask = { kind: "deleteBranch", type: "forceLocal", branch };
    }
  }

  function confirmDeleteBranch(a: AskOf<"deleteBranch">) {
    if (a.type === "remote" && a.remote) {
      const remote = a.remote;
      write((id) => deleteRemoteBranch(id, remote, a.branch), `Deleted ${remote}/${a.branch}`, `Deleting ${remote}/${a.branch}…`);
    } else {
      write((id) => deleteBranch(id, a.branch, true), `Deleted ${a.branch} · Ctrl+Z undoes it`, `Deleting ${a.branch}…`);
    }
  }

  async function runSequencer(a: AskOf<"sequencer">) {
    const pick = a.op === "cherryPick";
    const ok = await write(
      (id) => (pick ? cherryPick(id, a.id) : revertCommit(id, a.id)),
      undefined,
      `${pick ? "Cherry-picking" : "Reverting"} ${a.shortId}…`,
    );
    if (ok && !session.sequencer) {
      session.notice = `${pick ? "Cherry-picked" : "Reverted"} ${a.shortId} · Ctrl+Z undoes it`;
    }
  }

  const dialogActions: DialogActions = {
    merge: (a) => startMerge(a.rev, a.label),
    rebase: (a) => startRebase(a.onto),
    pull: (_, strategy, remember) => startPull(strategy, remember),
    push: (_, opts) => startPush(opts),
    branch: submitBranch,
    deleteBranch: confirmDeleteBranch,
    reset: (a, mode: ResetMode) =>
      write((id) => resetRepo(id, a.id, mode), `Reset (${mode}) to ${a.shortId} · Ctrl+Z undoes it`, `Resetting (${mode}) to ${a.shortId}…`),
    sequencer: runSequencer,
    stash: (_, message, includeUntracked) =>
      write((id) => stashSave(id, message, includeUntracked), "Stashed changes · Ctrl+Z undoes it", "Stashing…"),
    tag: (a, name, message) =>
      write((id) => createTag(id, name, a.target, message), `Created tag ${name}`, `Creating tag ${name}…`),
  };

  async function openPrForBranch(branch: string) {
    if (!opened) {
      return;
    }
    try {
      const url = await prUrl(opened.id, branch);
      if (url) {
        await openExternalUrl(url);
      } else {
        session.notice = "No GitHub or Bitbucket remote found for this branch";
      }
    } catch (err) {
      session.error = String(err);
    }
  }

  function onKeydown(event: KeyboardEvent) {
    if (!active || suspended || dialogOpen || !opened) {
      return;
    }
    const pane = paneKey(event);
    if (pane) {
      event.preventDefault();
      if (layout === "switch") {
        shownPane = pane === "graph" ? "history" : "inspector";
      }
      if (pane === "graph") {
        tick().then(() => graph?.focus());
        return;
      }
      inspector = pane;
      closeDetail();
      edits.done = null;
      if (pane === "working") {
        tick().then(() => workingCopy?.focus());
      }
      return;
    }
    for (const [matches, name] of commandKeys) {
      if (matches(event)) {
        event.preventDefault();
        command(name);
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
      cyclePanes(event.shiftKey ? -1 : 1);
      return;
    }
    if (event.key === "Escape" && sideOpen) {
      sideOpen = false;
      return;
    }
    if (event.key === "Escape" && !inTextField(event.target)) {
      if (layout === "switch" && shownPane === "inspector") {
        shownPane = "history";
        closeDetail();
      } else if (detail) {
        closeDetail();
      } else if (edits.done) {
        edits.done = null;
      } else if (inspector === "oplog") {
        inspector = "working";
      }
      return;
    }
    const kind = opLogKey(event);
    if (kind) {
      event.preventDefault();
      // A held Ctrl+Z would queue dozens of undos.
      if (!event.repeat) {
        command(kind);
      }
    }
  }

  function cyclePanes(step: number) {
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

  function copyHash(row: Row) {
    navigator.clipboard.writeText(row.id).then(
      () => (session.notice = `Copied ${row.shortId}`),
      (err) => (session.error = `Couldn't copy the hash: ${err}`),
    );
  }

  async function onCommit(message: string, options?: CommitOptions) {
    if (!(await write((id) => commit(id, message, options), undefined, options?.amend ? "Amending…" : "Committing…"))) {
      throw new Error("commit failed");
    }
    if (pullAfterCommit) {
      pullAfterCommit = false;
      startPull("auto", false);
    }
  }

  function selectRow(row: Row | null) {
    if (planning) {
      return;
    }
    if (row?.proposal) {
      detail = { kind: "proposal", id: row.proposal };
    } else if (row?.stash != null) {
      detail = { kind: "stash", index: row.stash };
    } else {
      detail = row && !row.wip ? { kind: "commit", id: row.id } : null;
      if (row?.wip) {
        inspector = "working";
      }
    }
    edits.done = null;
  }

  // The backend rebuilds the graph in a new order, which can take seconds on a big history.
  let shownOrderSeq = graphOrderOp.seq;
  $effect(() => {
    if (graphOrderOp.seq !== shownOrderSeq) {
      shownOrderSeq = graphOrderOp.seq;
      if (graphOrderOp.status === "running") {
        session.awaitRebuild(
          graphOrderOp.order === "ancestor" ? "Ordering history by ancestry…" : "Ordering history by date…",
          graphOrderOp.order,
        );
      } else if (graphOrderOp.status === "failed") {
        session.clearRebuild();
      }
    } else if (graphOrderOp.status === "failed" && session.rebuilding) {
      session.clearRebuild();
    }
  });

  listenWhileMounted(onRepoChanged((id) => session.outsideChange(id)));
  listenWhileMounted(
    onOverlapChanged((id) => {
      if (id === repoId) {
        overlapBump++;
      }
    }),
  );
  listenWhileMounted(
    onUnityScenes((id) => {
      if (active && id === repoId) {
        checkLfsFollow(id);
      }
    }),
  );
  listenWhileMounted(onTaskProgress((id, op, progress) => session.progress(id, op, progress)));

  onMount(() => session.load(path, onopenfail));
  onDestroy(() => {
    follow.destroy();
    session.destroy();
  });
</script>

<svelte:window onkeydown={onKeydown} />

<main class="app" bind:this={rootEl}>
  <RepoToolbar
    {path}
    root={opened?.root ?? null}
    {status}
    {branchName}
    {currentBranch}
    {rebasing}
    merging={!!merging}
    {can}
    {busy}
    {sideOpen}
    onsidebar={() => command("sidebar")}
    lastAction={session.lastAction}
    nextRedo={session.nextRedo}
    {onopenother}
    onnewbranch={() => (ask = { kind: "branch", mode: "create", at: null, atLabel: `detached HEAD (${branchName})` })}
    onfetch={() => command("fetch")}
    onpull={() => command("pull")}
    onpush={() => command("push")}
    onstash={() => command("stash")}
    onundo={() => command("undo")}
    onredo={() => command("redo")}
  />

  {#if session.error}
    <ErrorBanner message={session.error} onfix={handleErrorFix} ondismiss={() => (session.error = null)} />
  {/if}

  {#if opened && status}
    {#if merging}
      <MergeBanner
        theirs={merging.theirs}
        branch={branchName}
        left={conflicts.left}
        total={merging.conflicts.length}
        unconfirmed={conflicts.unconfirmed}
        {busy}
        oncommit={conflicts.commit}
        onabort={conflicts.abortMerge}
      />
    {:else if planning}
      <div class="banner plan" role="region" aria-label="Planning">
        <Icon name="edit" /> Planning a history edit of <b>{planning.plan.branch}</b> · nothing changes until Start
        <span class="sp"></span>
        <span class="ab">Ctrl+Z after Start undoes the whole rebase</span>
      </div>
    {:else if rebasing}
      <RebaseBanner
        rebase={rebasing}
        {busy}
        oncontinue={() => conflicts.stepRebase("continue")}
        onskip={() => conflicts.stepRebase("skip")}
        onabort={() => conflicts.stepRebase("abort")}
      />
    {:else if sequencer}
      <SequencerBanner
        {sequencer}
        {busy}
        oncontinue={() => conflicts.stepSequencer("continue")}
        onabort={() => conflicts.stepSequencer("abort")}
      />
    {/if}
    {#if layout === "switch" && !conflicted && !comparing}
      <div class="switchbar" role="tablist" aria-label="Pane" transition:slide={{ duration: slideMs(), easing: foldEase }}>
        <button role="tab" class="bare" class:on={shownPane === "history"} aria-selected={shownPane === "history"} onclick={() => (shownPane = "history")}>History</button>
        <button role="tab" class="bare" class:on={shownPane === "inspector"} aria-selected={shownPane === "inspector"} onclick={() => (shownPane = "inspector")}>
          {#if planning}Plan{:else if detail}Details{:else if inspector === "oplog"}Op log{:else}Changes <span class="n">{status.entries.length}</span>{/if}
        </button>
      </div>
    {/if}
    <div
      class="body"
      bind:this={bodyEl}
      class:merging={!!conflicted || !!comparing}
      class:side-open={sideOpen}
      data-layout={layout}
      data-shown={shownPane}
      style:--side-w={prefs.panes.sidebarWidth != null ? `${prefs.panes.sidebarWidth}px` : undefined}
      style:--insp-w={prefs.panes.inspectorWidth != null ? `${prefs.panes.inspectorWidth}px` : undefined}
      style:--hist-h={prefs.panes.stackHistoryHeight != null ? `${prefs.panes.stackHistoryHeight}px` : undefined}
    >
      {#if sideOpen}
        <button class="bare scrim" aria-label="Close sidebar" tabindex="-1" onclick={() => (sideOpen = false)} transition:fade={{ duration: slideMs() }}></button>
      {/if}
      <div class="contents" data-pane="sidebar">
        <Sidebar
          repoId={opened.id}
          revision={extrasRefsRevision}
          {active}
          {busy}
          {refreshingLocks}
          bind:data={branchData}
          merging={!!conflicted}
          selectedStash={detail?.kind === "stash" ? detail.index : null}
          proposals={activeProposals}
          worktrees={linkedWorktrees}
          stacks={stackList}
          selectedProposal={detail?.kind === "proposal" ? detail.id : null}
          workingOpen={inspector === "working" && !detail && !planning && !edits.done}
          changesCount={status.entries.length}
          oplogOpen={inspector === "oplog" && !detail}
          lfsInfo={lfs}
          {locks}
          tags={tagList}
          oncreatetag={() => (ask = newTagHere())}
          onpushtag={onPushTag}
          ondeletetag={onDeleteTag}
          ondeleteremotetag={onDeleteRemoteTag}
          onselecttag={fromDrawer(inspectCommit)}
          oncheckout={guardedCheckout}
          onmerge={(branch) => (ask = { kind: "merge", rev: branch, label: branch })}
          onrebase={(branch) => (ask = { kind: "rebase", onto: branch })}
          oncompare={(branch) => openCompare(currentPoint(), compareRev(branch))}
          oncomparetag={(tag) => openCompare(compareRev(tag), currentPoint())}
          oncreatebranch={(at) => (ask = { kind: "branch", mode: "create", at: at ?? null, atLabel: at ?? null })}
          onrenamebranch={(branch) => (ask = { kind: "branch", mode: "rename", currentName: branch })}
          ondeletebranch={onDeleteBranch}
          onsetupstream={(branch, upstream) =>
            write(
              (id) => setUpstream(id, branch, upstream),
              upstream ? `Tracking ${upstream}` : `Cleared upstream for ${branch}`,
              "Setting upstream…",
            )}
          oncheckoutremote={(remoteBranch) => (ask = { kind: "branch", mode: "checkoutRemote", remoteBranch })}
          onopenpr={openPrForBranch}
          onselectproposal={fromDrawer(showProposal)}
          onrejectproposals={rejectProposals}
          onrestack={runRestack}
          onopenstackpr={openStackPr}
          onproposeworktree={proposeWorktree}
          onstashselect={fromDrawer((index: number) => {
            detail = { kind: "stash", index };
            edits.done = null;
          })}
          onstashapply={(idx) => stashWrite("apply", idx)}
          onstashpop={(idx) => stashWrite("pop", idx)}
          onstashdrop={(idx) => stashWrite("drop", idx)}
          onrefreshlocks={() => refreshLocks(opened.id)}
          onunlock={onUnlockFile}
          onworking={fromDrawer(() => {
            inspector = "working";
            edits.done = null;
            closeDetail();
          })}
          onoplog={fromDrawer(toggleOpLog)}
        />
      </div>
      <Splitter
        orientation="vertical"
        label="Resize sidebar"
        class="side-split"
        onstart={() => (dragStartSidebar = measuredSidebarW())}
        ondrag={(d) => setPaneSize("sidebarWidth", clampSidebar(dragStartSidebar + d))}
        onstep={(d) => setPaneSize("sidebarWidth", clampSidebar(measuredSidebarW() + d))}
        onreset={() => setPaneSize("sidebarWidth", null)}
      />
      {#snippet opLog(repoId: number, onclose?: () => void)}
        <OpLogPanel
          {repoId}
          revision={revision + opLogBump}
          {busy}
          stats={opStats}
          reflog={reflogEntries}
          onundo={() => revert("undo")}
          onrestoreto={restoreToEntry}
          onrestorefiles={(entry) => write((id) => restoreFiles(id, entry.id), undefined, "Restoring files…")}
          onprune={pruneOpLog}
          onrestorereflog={(entry) => inspectCommit(entry.id)}
          {onclose}
        />
      {/snippet}
      {#if conflicted}
        {@const repoId = opened.id}
        {#snippet continueOp()}
          {#if rebasing}
            <section class="pane" aria-label="Step resolved">
              <div class="ph">Step {rebasing.step} of {rebasing.total} resolved</div>
              <div class="empty">
                <b>Every file of "{rebasing.subject}" is resolved</b>
                <span>Continue commits it and applies the next {rebasing.total - rebasing.step || "no"} commit{rebasing.total - rebasing.step === 1 ? "" : "s"}.</span>
                <span><button class="pri" disabled={busy} onclick={() => conflicts.stepRebase("continue")}>Continue rebase</button></span>
              </div>
            </section>
          {:else if sequencer}
            {@const verb = sequencer.kind === "cherryPick" ? "cherry-pick" : "revert"}
            <section class="pane" aria-label="Conflicts resolved">
              <div class="ph">{sequencer.shortId} resolved</div>
              <div class="empty">
                <b>Every file of "{sequencer.subject}" is resolved</b>
                <span>Continue commits the {verb}.</span>
                <span><button class="pri" disabled={busy} onclick={() => conflicts.stepSequencer("continue")}>Continue {verb}</button></span>
              </div>
            </section>
          {/if}
        {/snippet}
        <ConflictView
          {repoId}
          merge={conflicted}
          {revision}
          branch={rebasing && !merging ? `${rebasing.onto} (rebased so far)` : branchName}
          how={conflicts.how}
          bind:message={() => conflicts.draft, (v) => (conflicts.messageEdit = v)}
          {busy}
          suspended={tabSuspended}
          unityInfo={unityState}
          {locks}
          onresolvewith={conflicts.resolveText}
          onresolveside={conflicts.resolvePick}
          onresolveunity={conflicts.resolveUnity}
          oncommit={conflicts.commit}
          onsetupSmartMerge={setupAndRemergeUnity}
          onremergeUnity={conflicts.remergeUnity}
          onconfirmVerify={conflicts.confirmVerify}
          children={inspector === "oplog" ? () => opLog(repoId, () => (inspector = "working")) : undefined}
          whenResolved={merging ? undefined : continueOp}
        />
      {:else if comparing}
        {#key comparing.key}
          <CompareView
            repoId={opened.id}
            a={comparing.a}
            b={comparing.b}
            currentBranch={currentBranch?.name ?? null}
            root={opened.root}
            onlaunchfail={(message) => (session.error = message)}
            {busy}
            suspended={tabSuspended}
            ontake={takeFromCompare}
            onclose={() => {
              comparing = null;
              tick().then(() => graph?.focus());
            }}
          />
        {/key}
      {:else}
        <section class="pane center" aria-label="History" data-pane="graph" bind:clientWidth={() => centerW, (w) => w > 0 && (centerW = w)}>
          <div class="ph" bind:clientWidth={phW}>
            {#if !titleOff}<span class="title" transition:foldX={headFold()}><span class="nat" bind:offsetWidth={headW.title}>History</span></span>{/if}
            {#if !ctOff}<span class="ct" transition:foldX={headFold()}><span class="nat" bind:offsetWidth={headW.ct}>· all branches</span></span>{/if}
            {#if !orderOff}<span class="ordwrap" transition:foldX={headFold()}
                ><span class="nat" bind:offsetWidth={headW.order}><GraphOrderToggle onerror={(message) => (session.error = message)} /></span></span
              >{/if}
            <!-- One control anchored at the right: it widens leftward from the button to the find bar, which is laid out at its final width from the first frame. -->
            <span class="findctl" class:open={finding} class:easing={findEasing} class:back={findBack} style:--find-w="{findWShown}px">
              {#if finding}
                <span class="findpane" in:fade={{ duration: fadeMs() }} out:fade={lateFade()}>
                  <FindBar
                    bind:this={findBar}
                    repoId={opened.id}
                    graphVersion={opened.graphVersion}
                    compact={findCompact}
                    bind:hits={findHits}
                    onreveal={(row) => graph?.reveal(row)}
                    onclose={() => {
                      finding = false;
                      graph?.focus();
                    }}
                  />
                </span>
              {:else}
                <button class="bare findbtn" title="Find commits (Ctrl+F)" onclick={() => command("find")} in:fade={lateFade()} out:fade={{ duration: fadeMs() }}
                  ><Icon name="search" /> Find {#if !ctOff}<span class="k" transition:foldX>Ctrl+F</span>{/if}</button
                >
              {/if}
            </span>
          </div>
          {#key opened.id}
            {@const id = opened.id}
            <Graph
              bind:this={graph}
              repoId={id}
              rowCount={edits.preview?.rows ?? opened.rows}
              rows={edits.preview ? (start, count) => previewRows(id, start, count) : undefined}
              rowsVersion={`${opened.graphVersion}:${edits.preview?.version ?? 0}`}
              bind:selected={selectedRow}
              onselect={selectRow}
              oncopy={copyHash}
              hits={finding ? findHits : null}
              fadedIds={staleOriginIds}
              onedit={planning ? undefined : editRow}
              onmenu={planning ? undefined : (row, x, y) => (rowMenu = { row, x, y })}
              oncompare={planning ? undefined : (ra, rb) => openCompare(rowPoint(ra), rowPoint(rb))}
              renaming={edits.renaming?.index ?? null}
              onrename={(subject) => edits.rename(subject)}
              onopen={layout === "switch" ? () => (shownPane = "inspector") : undefined}
              oncheckout={planning ? undefined : checkoutRow}
            />
          {/key}
        </section>
        {#if layout === "stack"}
          <Splitter
            orientation="horizontal"
            label="Resize history"
            onstart={() => (dragStartHistory = measuredHistoryH())}
            ondrag={(d) => setPaneSize("stackHistoryHeight", clampHistory(dragStartHistory + d))}
            onstep={(d) => setPaneSize("stackHistoryHeight", clampHistory(measuredHistoryH() + d))}
            onreset={() => setPaneSize("stackHistoryHeight", null)}
          />
        {:else}
          <Splitter
            orientation="vertical"
            label="Resize inspector"
            class="insp-split"
            onstart={() => (dragStartInspector = measuredInspectorW())}
            ondrag={(d) => setPaneSize("inspectorWidth", clampInspector(dragStartInspector - d))}
            onstep={(d) => setPaneSize("inspectorWidth", clampInspector(measuredInspectorW() - d))}
            onreset={() => setPaneSize("inspectorWidth", null)}
          />
        {/if}
        <aside class="pane inspector" bind:this={inspEl} data-pane="inspector">
          {#if planning}
            {#key planning}
              <PlanEditor
                repoId={opened.id}
                plan={planning.plan}
                preset={planning.preset}
                branches={branchData?.local.filter((b) => !b.current).map((b) => b.name) ?? []}
                {busy}
                onpreview={(rows) => edits.showPreview(rows)}
                onstart={(run) => edits.start(run)}
                oncancel={() => edits.close()}
              />
            {/key}
          {:else if detail && (detail.kind !== "proposal" || currentProposal)}
            <DetailPane
              bind:detail
              repoId={opened.id}
              root={opened.root}
              findQuery={finding ? (findHits?.query ?? null) : null}
              proposal={currentProposal}
              {busy}
              suspended={tabSuspended}
              onstash={stashWrite}
              onapprove={approveProposal}
              onrequestchanges={requestProposalChanges}
              onreject={(proposalId) => rejectProposals([proposalId])}
              onlaunchfail={(message) => (session.error = message)}
              onselectcommit={inspectCommit}
              commitActions={(c) => {
                const { create, apply } = commitActions(c);
                return [...create, ...apply];
              }}
              onclose={closeDetail}
            />
          {:else if edits.done}
            {@const repoId = opened.id}
            {@const done = edits.done}
            <PlanDone
              {done}
              {busy}
              onundo={() => revert("undo")}
              onforcepush={() => (ask = { kind: "push", initialForce: true })}
              onopenpr={() => openPrForBranch(done.branch)}
            >
              {@render opLog(repoId)}
            </PlanDone>
          {:else if inspector === "oplog"}
            {@render opLog(opened.id, () => (inspector = "working"))}
          {:else}
            <WorkingCopy
              bind:this={workingCopy}
              repoId={opened.id}
              {status}
              foldDiff={foldsDiff(layout, windowSize.height)}
              {revision}
              branch={branchName}
              {busy}
              suspended={tabSuspended}
              lastAction={session.lastAction}
              {metaIssues}
              {locks}
              lfsPatterns={lfs?.trackedPatterns ?? []}
              locksSupported={lfs?.supportsLocks ?? false}
              overlap={watch.radar}
              {pullAfterCommit}
              onpull={() => startPull("auto", false)}
              oncommitpull={commitThenPull}
              onmerge={(b) => (ask = { kind: "merge", rev: b, label: b })}
              onlaunchfail={(message) => (session.error = message)}
              bind:selected={selectedFile}
              onstage={(paths) => writeStatus((id) => stage(id, paths), undefined, `Staging ${files(paths)}…`)}
              onunstage={(paths) => writeStatus((id) => unstage(id, paths), undefined, `Unstaging ${files(paths)}…`)}
              ondiscard={(paths) => writeStatus((id) => discard(id, paths), undefined, `Discarding ${files(paths)}…`)}
              onhunk={onHunk}
              onlines={onLines}
              onlock={onLockFile}
              onunlock={onUnlockFile}
              oncommit={onCommit}
              ondraft={draftCommitMessage}
              onstash={() => (ask = { kind: "stash" })}
              onhistory={(p) => openFileInspect(p, "history")}
              onblame={(p) => openFileInspect(p, "blame")}
            />
          {/if}
        </aside>
      {/if}
      {#if watch.headsUp.length && !conflicted && !comparing}
        <OverlapHeadsUp
          files={watch.headsUp}
          busy={busy || !!fetching}
          onpull={() => {
            watch.dismiss();
            startPull("auto", false);
          }}
          oncommitpull={commitThenPull}
          onmerge={(b) => {
            watch.dismiss();
            ask = { kind: "merge", rev: b, label: b };
          }}
          onsee={seeTheirChange}
          ondismiss={() => watch.dismiss()}
        />
      {:else if (follow.waiting || follow.offers.length) && !conflicted && !comparing}
        <LfsHeadsUp
          waiting={follow.waiting}
          offer={follow.offers[0] ?? null}
          busy={busy || !!fetching}
          ondownload={() => followLfs(null, null)}
          onfollow={followScene}
          onshow={() => (ask = { kind: "lfs" })}
          ondismiss={() => (follow.waiting ? follow.dismissWaiting() : follow.dismissOffer())}
        />
      {/if}
    </div>
    {#if rowMenu}
      <ContextMenu x={rowMenu.x} y={rowMenu.y} items={menuItems(rowMenu.row, rowMenu.x, rowMenu.y)} onclose={() => (rowMenu = null)} />
    {/if}
    {#if checkoutMenu}
      <ContextMenu x={checkoutMenu.x} y={checkoutMenu.y} items={checkoutMenu.items} onclose={() => (checkoutMenu = null)} />
    {/if}
    <RepoDialogs
      bind:ask
      repoId={opened.id}
      repoName={repoName(opened.root)}
      {branchName}
      {status}
      {busy}
      {locksSupported}
      on={dialogActions}
    />
  {:else}
    <div class="start empty">
      {#if session.loading}
        <b>Opening…</b>
      {:else}
        <b>gitgud</b>
        <span>Open a repository to see its history and changes.</span>
      {/if}
    </div>
  {/if}

  <StatusStrip
    {repoId}
    root={opened?.root ?? null}
    {fetching}
    busy={stripBusy}
    working={stripWorking}
    writeWorking={session.busy ? session.working : null}
    notice={session.notice}
    {upstreamLine}
    radar={watch.radar}
    {active}
    {git}
    {onopensettings}
    {onshowclone}
    onerror={(message) => (session.error = message)}
  />
</main>

<style>
  .app {
    position: relative;
    overflow: clip;
    flex: 1;
    min-height: 0;
    height: 100%;
    display: flex;
    flex-direction: column;
    background: var(--bg);
  }
  .sp {
    flex: 1;
  }
  .banner.plan {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 6px 12px;
    background: var(--sel);
    border-bottom: 1px solid var(--line);
    font-weight: 500;
    white-space: nowrap;
    flex: none;
  }
  .body {
    --side-w: 210px;
    --insp-w: clamp(380px, 36vw, 560px);
    position: relative;
    flex: 1;
    min-height: 0;
    display: grid;
    /* Side panes give way to their drag minimums (clampSidebar / clampInspector) before history drops below 260px. */
    grid-template-columns: minmax(150px, var(--side-w)) 5px minmax(260px, 1fr) 5px minmax(300px, var(--insp-w));
  }
  .body.merging {
    grid-template-columns: minmax(150px, var(--side-w)) 5px minmax(260px, 1fr);
  }
  /* R14-B Reflow: the sidebar becomes a drawer, then history stacks over the inspector, or one pane shows at a time. */
  .body:not([data-layout="full"]) > :global(.side-split) {
    display: none;
  }
  .body:not([data-layout="full"]) > .contents > :global(.side) {
    position: absolute;
    top: 0;
    bottom: 0;
    left: 0;
    z-index: 40;
    width: min(280px, calc(100% - 48px));
    box-shadow: 0 10px 40px color-mix(in srgb, #000 28%, transparent);
    transform: translateX(-105%);
    visibility: hidden;
    transition:
      transform 0.26s cubic-bezier(0.2, 0.7, 0.2, 1),
      visibility 0s 0.26s;
  }
  .body.side-open > .contents > :global(.side) {
    transform: none;
    visibility: visible;
    transition: transform 0.26s cubic-bezier(0.2, 0.7, 0.2, 1);
  }
  @media (prefers-reduced-motion: reduce) {
    .body > .contents > :global(.side) {
      transition: none !important;
    }
  }
  .scrim {
    position: absolute;
    inset: 0;
    z-index: 39;
    background: color-mix(in srgb, #000 30%, transparent);
  }
  .body[data-layout="drawer"] {
    grid-template-columns: minmax(200px, 1fr) 5px minmax(280px, var(--insp-w));
  }
  .body[data-layout="stack"] {
    grid-template-columns: minmax(0, 1fr);
    grid-template-rows: minmax(80px, var(--hist-h, 42%)) 5px minmax(0, 1fr);
  }
  .body[data-layout="switch"] {
    grid-template-columns: minmax(0, 1fr);
  }
  .body[data-layout="switch"] > :global(.insp-split),
  .body[data-layout="switch"][data-shown="history"] > .inspector,
  .body[data-layout="switch"][data-shown="inspector"] > .center {
    display: none;
  }
  .body:not([data-layout="full"]) > :global(.headsup) {
    top: 12px;
    left: 12px;
    right: auto;
    bottom: auto;
    width: min(440px, calc(100% - 24px));
  }
  .body.merging:not([data-layout="full"]) {
    grid-template-columns: minmax(0, 1fr);
    grid-template-rows: none;
  }
  .switchbar {
    flex: none;
    display: flex;
    align-items: center;
    gap: 2px;
    height: 30px;
    padding: 0 6px;
    background: var(--panel);
    border-bottom: 1px solid var(--line);
  }
  .switchbar button {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    height: 22px;
    padding: 0 10px;
    border-radius: 5px;
    color: var(--muted);
    font-weight: 500;
  }
  .switchbar button.on {
    background: var(--sel);
    color: var(--fg);
  }
  .switchbar .n {
    font: 10.5px var(--mono);
  }
  @media (min-width: 2400px) {
    .body:not(.merging) {
      --side-w: 240px;
      --insp-w: min(1150px, 46vw);
    }
  }
  .body > .contents > :global(.side) {
    border-right: 0;
  }
  .pane {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    background: var(--panel);
  }
  .pane.center {
    overflow: hidden;
  }
  .ordwrap {
    display: inline-flex;
  }
  .title,
  .nat {
    display: inline-flex;
    align-items: center;
  }
  /* The find control: its right edge stays put and its width eases, so it grows leftward from the button.
     The header's folds close by the same amount at the same pace, so the row never overflows. */
  .findctl {
    position: relative;
    align-self: stretch;
    margin-left: auto;
    flex: 0 1 auto;
    min-width: 0;
    width: auto;
    display: flex;
    align-items: center;
    justify-content: flex-end;
    overflow: hidden;
    interpolate-size: allow-keywords;
  }
  .findctl.easing {
    transition: width 0.26s cubic-bezier(0.2, 0.7, 0.2, 1);
  }
  /* foldBack: closing plays the opening's curve backwards. */
  .findctl.easing.back {
    transition-timing-function: cubic-bezier(0.8, 0, 0.8, 0.3);
  }
  .findctl.open {
    width: var(--find-w);
  }
  /* Out of the flow, so the closed control's width is the button's alone and the transition starts there. */
  .findpane {
    position: absolute;
    top: 0;
    right: 0;
    bottom: 0;
    width: var(--find-w);
    display: flex;
    align-items: center;
  }
  @media (prefers-reduced-motion: reduce) {
    .findctl.easing {
      transition: none;
    }
  }
  .findbtn .k {
    display: inline-block;
  }
  .contents {
    display: contents;
  }
  .findbtn {
    all: unset;
    text-transform: none;
    letter-spacing: 0;
    cursor: default;
    padding: 0 4px;
    border-radius: 3px;
  }
  .findbtn:hover {
    background: var(--hover);
    color: var(--fg);
  }
  .center > :global(.graph) {
    flex: 1;
  }
  .inspector {
    overflow: hidden;
  }
  .inspector > :global(.detail),
  .inspector > :global(.oplog),
  .inspector > :global(.fhb) {
    flex: 1;
    min-height: 0;
  }
  .start {
    flex: 1;
  }
</style>
