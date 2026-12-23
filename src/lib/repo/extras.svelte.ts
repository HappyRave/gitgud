import {
  opLogStats,
  outsideReflog,
  repoRefsExtras,
  repoStatusExtras,
  stagedReversions,
  staleOriginCommits,
  unityMetaIssues,
  type Branches,
  type BranchStack,
  type Inbox,
  type LfsInfo,
  type LfsLock,
  type MetaIssue,
  type OpLogStats,
  type ProposalSummary,
  type ReflogEntry,
  type Reversion,
  type StashEntry,
  type TagInfo,
  type UnityInfo,
  type UnreadableProposal,
  type WorktreeInfo,
} from "$lib/api";
import { NO_STATS, type ChangeStatsBySide } from "$lib/changes/rows";
import { age } from "$lib/time";
import type { RepoSession } from "./session.svelte";

export class RepoExtras {
  unityState = $state.raw<UnityInfo | null>(null);
  /** Apart from `unityState`, which is a new object on every refs read. */
  isUnity = $derived(!!this.unityState?.isUnity);
  metaIssues = $state.raw<MetaIssue[]>([]);
  /** Staged files going back to an older version, newest commit undone first. */
  reversions = $state.raw<Reversion[]>([]);
  lfs = $state.raw<LfsInfo | null>(null);
  locksSupported = $derived(this.lfs?.supportsLocks ?? false);
  /** The locks as the server last gave them. */
  lockList = $state.raw<LfsLock[]>([]);
  locks = $derived(this.locksSupported ? this.lockList : []);
  refreshingLocks = $state(false);
  opLogBump = $state(0);
  tagList = $state.raw<TagInfo[]>([]);
  stackList = $state.raw<BranchStack[]>([]);
  proposalList = $state.raw<ProposalSummary[]>([]);
  unreadableProposals = $state.raw<UnreadableProposal[]>([]);
  worktreeList = $state.raw<WorktreeInfo[]>([]);
  linkedWorktrees = $derived(this.worktreeList.filter((w) => !w.isMain));
  activeProposals = $derived(
    this.proposalList.filter((p) => p.status === "pending" || p.status === "changesRequested"),
  );
  opStats = $state.raw<OpLogStats | null>(null);
  reflogEntries = $state.raw<ReflogEntry[]>([]);
  staleOriginIds = $state.raw<ReadonlySet<string>>(new Set());
  branchData = $state.raw<Branches | null>(null);
  hasRemote = $derived((this.branchData?.remotes.length ?? 0) > 0);
  currentBranch = $derived(this.branchData?.local.find((b) => b.current) ?? null);
  upstreamLine = $derived.by(() => {
    const branch = this.currentBranch;
    if (!branch?.upstream) {
      return null;
    }
    const { ahead, behind, upstream } = branch;
    const apart = ahead || behind;
    const fetched = this.branchData?.fetched;
    return {
      state: apart ? `↑${ahead} ↓${behind}` : "Up to date",
      upstream: apart ? ` against ${upstream}` : ` with ${upstream}`,
      fetched: ` · ${fetched ? `fetched ${age(fetched) === "now" ? "just now" : `${age(fetched)} ago`}` : "never fetched"}`,
    };
  });
  stashList = $state.raw<StashEntry[]>([]);
  branchError = $state<string | null>(null);
  stashError = $state<string | null>(null);
  extrasRevision = $state(0);
  extrasRefsRevision = $state(0);
  /** Bumped by Retry, to read the refs extras again. */
  refsRetries = $state(0);
  /** Lines added / removed per changed file (R20 W2). */
  stats = $state.raw<ChangeStatsBySide>(NO_STATS);

  localBranch(name: string) {
    return this.branchData?.local.find((b) => b.name === name) ?? null;
  }

  /** Follows the session's revision on the active tab: the first at once, the next ones once they settle. */
  syncRevision(key: "extrasRevision" | "extrasRefsRevision", active: boolean, rev: number): (() => void) | undefined {
    if (!active || this[key] === rev) {
      return;
    }
    if (this[key] === 0) {
      this[key] = rev;
      return;
    }
    const timer = setTimeout(() => (this[key] = rev), 250);
    return () => clearTimeout(timer);
  }

  loadRefsExtras(id: number): () => void {
    let stale = false;
    repoRefsExtras(id).then(
      (res) => {
        if (stale) {
          return;
        }
        if (res.unity) {
          this.unityState = res.unity;
          if (!res.unity.isUnity) {
            this.metaIssues = [];
          }
        } else if (res.unityError) {
          console.error("unity info:", res.unityError);
        }
        if (res.branches) {
          this.branchData = res.branches;
          this.branchError = null;
        } else {
          this.branchError = res.branchError;
        }
        if (res.stashes) {
          this.stashList = res.stashes;
          this.stashError = null;
        } else {
          this.stashError = res.stashError;
        }
        if (res.lfs) {
          this.lfs = res.lfs;
        } else if (res.lfsError) {
          console.error("lfs info:", res.lfsError);
        }
        if (res.tags) {
          this.tagList = res.tags;
        } else if (res.tagsError) {
          console.error("tags:", res.tagsError);
        }
        if (res.stacks) {
          this.stackList = res.stacks;
        } else if (res.stacksError) {
          console.error("branch stacks:", res.stacksError);
        }
        if (res.worktrees) {
          this.worktreeList = res.worktrees;
        } else if (res.worktreesError) {
          console.error("worktrees:", res.worktreesError);
        }
      },
      (err) => console.error("repo refs extras:", err),
    );
    return () => {
      stale = true;
    };
  }

  showInbox(inbox: Inbox) {
    this.proposalList = inbox.proposals;
    this.unreadableProposals = inbox.unreadable;
  }

  loadStatusExtras(id: number): () => void {
    let stale = false;
    repoStatusExtras(id).then(
      (res) => {
        if (stale) {
          return;
        }
        if (res.changeStats) {
          this.stats = {
            staged: new Map(res.changeStats.staged.map((f) => [f.path, f])),
            unstaged: new Map(res.changeStats.unstaged.map((f) => [f.path, f])),
          };
        } else if (res.changeStatsError) {
          console.error("change stats:", res.changeStatsError);
        }
        if (res.proposals) {
          this.showInbox(res.proposals);
        } else if (res.proposalsError) {
          console.error("proposals:", res.proposalsError);
        }
      },
      (err) => console.error("repo status extras:", err),
    );
    return () => {
      stale = true;
    };
  }

  loadUnityMetaIssues(id: number): () => void {
    let stale = false;
    unityMetaIssues(id).then(
      (m) => {
        if (!stale) {
          this.metaIssues = m;
        }
      },
      (err) => console.error("unity meta issues:", err),
    );
    return () => {
      stale = true;
    };
  }

  loadReversions(id: number): () => void {
    let stale = false;
    stagedReversions(id).then(
      (r) => {
        if (!stale) {
          this.reversions = r;
        }
      },
      (err) => console.error("staged reversions:", err),
    );
    return () => {
      stale = true;
    };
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
      .catch((err) => {
        if (!stale && session.current(id)) {
          this.staleOriginIds = new Set();
          session.reportError(err);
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
  getActive: () => boolean;
  getInspector: () => "working" | "oplog";
  getPushed: () => string | null | undefined;
}

export function attachRepoEffects(deps: RepoEffectsDeps) {
  const { session, extras } = deps;

  $effect.pre(() => extras.syncRevision("extrasRevision", deps.getActive(), session.revision));
  $effect.pre(() => extras.syncRevision("extrasRefsRevision", deps.getActive(), session.refsRevision));

  $effect(() => {
    const id = session.id;
    void extras.refsRetries;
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
    return extras.loadStatusExtras(id);
  });

  $effect(() => {
    const id = session.id;
    if (id === null || extras.extrasRevision === 0) {
      return;
    }
    return extras.loadReversions(id);
  });

  $effect(() => {
    const id = session.id;
    if (id === null || extras.extrasRevision === 0 || !extras.isUnity) {
      return;
    }
    return extras.loadUnityMetaIssues(id);
  });

  $effect(() => extras.loadStaleOrigin(session.id, deps.getPushed(), session, deps.getPushed));

  $effect(() => {
    void extras.opLogBump;
    if (!deps.getActive() || !session.opened || deps.getInspector() !== "oplog") {
      return;
    }
    return extras.loadOpLogExtras(session.opened.id, session.revision, session);
  });
}
