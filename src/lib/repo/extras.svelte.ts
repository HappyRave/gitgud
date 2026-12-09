import {
  backgroundRefresh,
  branchStacks,
  changeStats,
  reviewedFiles,
  setReviewed,
  lfsInfo,
  lfsLocks,
  opLogStats,
  outsideReflog,
  prefetchUpstreamLfs,
  proposalsList,
  refreshRefs,
  staleOriginCommits,
  tags,
  unityInfo,
  unityMetaIssues,
  worktreesList,
  type Branches,
  type BranchStack,
  type LfsInfo,
  type LfsLock,
  type MetaIssue,
  type OpLogStats,
  type ProposalSummary,
  type ReflogEntry,
  type TagInfo,
  type UnityInfo,
  type WorktreeInfo,
} from "$lib/api";
import { NO_STATS, type ChangeStatsBySide } from "$lib/changes/rows";
import type { OverlapWatch } from "$lib/overlap/watch.svelte";
import { prefs } from "$lib/prefs.svelte";
import type { RepoSession } from "./session.svelte";

export class RepoExtras {
  unityState = $state.raw<UnityInfo | null>(null);
  metaIssues = $state.raw<MetaIssue[]>([]);
  lfs = $state.raw<LfsInfo | null>(null);
  locksSupported = $derived(this.lfs?.supportsLocks ?? false);
  locks = $state.raw<LfsLock[]>([]);
  refreshingLocks = $state(false);
  opLogBump = $state(0);
  tagList = $state.raw<TagInfo[]>([]);
  stackList = $state.raw<BranchStack[]>([]);
  proposalList = $state.raw<ProposalSummary[]>([]);
  worktreeList = $state.raw<WorktreeInfo[]>([]);
  linkedWorktrees = $derived(this.worktreeList.filter((w) => !w.isMain));
  activeProposals = $derived(
    this.proposalList.filter((p) => p.status === "pending" || p.status === "changesRequested"),
  );
  opStats = $state.raw<OpLogStats | null>(null);
  reflogEntries = $state.raw<ReflogEntry[]>([]);
  staleOriginIds = $state.raw<ReadonlySet<string>>(new Set());
  branchData = $state.raw<Branches | null>(null);
  currentBranch = $derived(this.branchData?.local.find((b) => b.current) ?? null);
  extrasRevision = $state(0);
  extrasRefsRevision = $state(0);
  overlapBump = $state(0);
  /** Lines added / removed per changed file (R20 W2). */
  stats = $state.raw<ChangeStatsBySide>(NO_STATS);
  /** Changed files ticked as reviewed (R20 W1). */
  reviewed = $state.raw<ReadonlySet<string>>(new Set());

  /** Ticks or clears `paths` at once, then takes the backend's list. */
  review(id: number, paths: string[], on: boolean) {
    const next = new Set(this.reviewed);
    for (const p of paths) {
      if (on) {
        next.add(p);
      } else {
        next.delete(p);
      }
    }
    this.reviewed = next;
    setReviewed(id, paths, on).then(
      (list) => (this.reviewed = new Set(list)),
      (err) => console.error("set reviewed:", err),
    );
  }

  syncRevision(active: boolean, rev: number): (() => void) | undefined {
    if (!active) {
      return;
    }
    if (this.extrasRevision === 0) {
      this.extrasRevision = rev;
      return;
    }
    const timer = setTimeout(() => (this.extrasRevision = rev), 250);
    return () => clearTimeout(timer);
  }

  syncRefsRevision(active: boolean, rev: number): (() => void) | undefined {
    if (!active) {
      return;
    }
    if (this.extrasRefsRevision === 0) {
      this.extrasRefsRevision = rev;
      return;
    }
    const timer = setTimeout(() => (this.extrasRefsRevision = rev), 250);
    return () => clearTimeout(timer);
  }

  loadRefsExtras(id: number): () => void {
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
    void take("unity info", unityInfo(id), (u) => {
      this.unityState = u;
      if (!u.isUnity) {
        this.metaIssues = [];
      }
    });
    void take("lfs info", lfsInfo(id), (info) => (this.lfs = info));
    void take("tags", tags(id), (list) => (this.tagList = list));
    void take("branch stacks", branchStacks(id), (list) => (this.stackList = list));
    void take("worktrees", worktreesList(id), (list) => (this.worktreeList = list));
    return () => {
      stale = true;
    };
  }

  loadStatusExtras(id: number, isUnity: boolean): () => void {
    let stale = false;
    changeStats(id).then(
      (s) => {
        if (!stale) {
          this.stats = {
            staged: new Map(s.staged.map((f) => [f.path, f])),
            unstaged: new Map(s.unstaged.map((f) => [f.path, f])),
          };
        }
      },
      (err) => console.error("change stats:", err),
    );
    reviewedFiles(id).then(
      (list) => {
        if (!stale) {
          this.reviewed = new Set(list);
        }
      },
      (err) => console.error("reviewed files:", err),
    );
    proposalsList(id).then(
      (list) => {
        if (!stale) {
          this.proposalList = list;
        }
      },
      (err) => console.error("proposals:", err),
    );
    if (isUnity) {
      unityMetaIssues(id).then(
        (m) => {
          if (!stale) {
            this.metaIssues = m;
          }
        },
        (err) => console.error("unity meta issues:", err),
      );
    }
    return () => {
      stale = true;
    };
  }

  refreshLocks(id: number, session: RepoSession) {
    this.refreshingLocks = true;
    const req = lfsLocks(id);
    void session.activity("Checking LFS locks…", () => req).catch(() => {});
    req
      .then(
        (list) => {
          if (session.current(id)) {
            this.locks = list;
          }
        },
        (err) => console.error("lfs locks:", err),
      )
      .finally(() => {
        if (session.current(id)) {
          this.refreshingLocks = false;
        }
      });
  }

  loadStaleOrigin(id: number | null, pushed: string | null | undefined, session: RepoSession, getPushed: () => string | null | undefined): (() => void) | undefined {
    if (id === null || !pushed) {
      this.staleOriginIds = new Set();
      return;
    }
    let stale = false;
    staleOriginCommits(id, pushed)
      .then((ids) => {
        if (!stale && session.current(id) && getPushed() === pushed) {
          this.staleOriginIds = new Set(ids);
        }
      })
      .catch(() => {
        if (!stale) {
          this.staleOriginIds = new Set();
        }
      });
    return () => {
      stale = true;
    };
  }

  loadOpLogExtras(id: number, rev: number, session: RepoSession): () => void {
    let stale = false;
    opLogStats(id)
      .then((s) => {
        if (!stale && session.current(id) && session.revision === rev) {
          this.opStats = s;
        }
      })
      .catch((err) => console.error("op log stats:", err));
    outsideReflog(id, 50)
      .then((r) => {
        if (!stale && session.current(id) && session.revision === rev) {
          this.reflogEntries = r;
        }
      })
      .catch((err) => console.error("outside reflog:", err));
    return () => {
      stale = true;
    };
  }
}

export interface RepoEffectsDeps {
  session: RepoSession;
  extras: RepoExtras;
  watch: OverlapWatch;
  getActive: () => boolean;
  getConflicted: () => boolean;
  getInspector: () => "working" | "oplog";
  getPushed: () => string | null | undefined;
  checkLfsFollow: (id: number) => (() => void) | undefined;
}

export function attachRepoEffects(deps: RepoEffectsDeps) {
  const { session, extras, watch } = deps;

  $effect.pre(() => extras.syncRevision(deps.getActive(), session.revision));
  $effect.pre(() => extras.syncRefsRevision(deps.getActive(), session.refsRevision));

  $effect(() => {
    const id = session.id;
    if (id === null || extras.extrasRefsRevision === 0) {
      return;
    }
    return extras.loadRefsExtras(id);
  });

  $effect(() => {
    const id = session.id;
    if (id === null || extras.extrasRevision === 0) {
      return;
    }
    return extras.loadStatusExtras(id, !!extras.unityState?.isUnity);
  });

  $effect(() => extras.loadStaleOrigin(session.id, deps.getPushed(), session, deps.getPushed));

  $effect(() => {
    void extras.opLogBump;
    if (!deps.getActive() || !session.opened || deps.getInspector() !== "oplog") {
      return;
    }
    return extras.loadOpLogExtras(session.opened.id, session.revision, session);
  });

  // Locks ask the server (`git lfs locks --verify`): once per repo, then after lock / unlock / push
  // and the background fetch, never on every status read.
  $effect(() => {
    const id = session.id;
    if (id === null || !extras.locksSupported) {
      extras.locks = [];
      return;
    }
    extras.refreshLocks(id, session);
  });

  $effect(() => {
    const id = session.id;
    if (!deps.getActive() || id === null) {
      return;
    }
    // Every 2 min for the active tab (R11 Q3, Max: "2 minutes"), so the overlap radar is fresh.
    const timer = setInterval(() => {
      if (deps.getActive() && session.current(id) && !session.fetching && !deps.getConflicted() && !session.busy) {
        deps.checkLfsFollow(id);
        backgroundRefresh(id, 110)
          .then(async (ok) => {
            if (ok && session.current(id)) {
              const next = await refreshRefs(id);
              if (session.current(id)) {
                await session.presentRefs(next);
                extras.overlapBump++;
              }
              if (extras.locksSupported) {
                extras.refreshLocks(id, session);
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
    const id = session.id;
    void extras.overlapBump;
    if (id === null || extras.extrasRevision === 0) {
      return;
    }
    return watch.schedule(id, () => session.opened?.root ?? null);
  });

  // R17: a partial repo follows its scenes after every HEAD move or edit; a scene opened in Unity
  // comes as `unity-scenes` (Unity writes only under the ignored Library/), else on the 2-min tick.
  $effect(() => {
    const id = session.id;
    if (id === null || extras.extrasRevision === 0) {
      return;
    }
    return deps.checkLfsFollow(id);
  });
}
