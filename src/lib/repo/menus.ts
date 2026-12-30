import type { Row } from "$lib/api";
import { rev as compareRev, WORKING_COPY } from "$lib/compare/points";
import { grouped, type MenuContent, type MenuItem } from "$lib/menu";
import type { Conflicts } from "$lib/merge/conflicts.svelte";
import { isTip, type HistoryEdits, type RowEdit } from "$lib/plan/edits.svelte";
import { refsMenu, stashMenu, type RefMenuContext } from "$lib/refs/menus";
import type { RepoActions } from "./actions.svelte";
import type { RepoCommands } from "./commands.svelte";
import type { RepoExtras } from "./extras.svelte";
import type { RepoNavigation } from "./navigation.svelte";
import { proposalMenu, workingMenu } from "./rowMenus";
import type { RepoSession } from "./session.svelte";

export interface RepoMenusDeps {
  session: RepoSession;
  conflicts: Conflicts;
  extras: RepoExtras;
  edits: HistoryEdits;
  nav: RepoNavigation;
  actions: RepoActions;
  commands: RepoCommands;
}

/** What the menus of branches, tags and stashes run. */
export const refActions = (nav: RepoNavigation, actions: RepoActions) => ({
  oncheckout: actions.guardedCheckout,
  oncheckoutremote: nav.openCheckoutRemote,
  onmerge: nav.openMerge,
  onrebase: nav.openRebase,
  oncompare: nav.compareBranch,
  oncomparetag: nav.compareTag,
  oncreatebranch: nav.openBranchCreate,
  onrenamebranch: nav.openBranchRename,
  ondeletebranch: actions.deleteBranch,
  onsetupstream: actions.setBranchUpstream,
  onopenpr: actions.openPrForBranch,
  onstashapply: actions.stashApply,
  onstashpop: actions.stashPop,
  onstashdrop: actions.stashDrop,
  onselecttag: nav.selectTagFromDrawer,
  onpushtag: actions.pushTag,
  ondeletetag: actions.deleteTag,
  ondeleteremotetag: nav.openDeleteRemoteTag,
});

/** The right-click menus of the history and of what it points at. */
export class RepoMenus {
  constructor(readonly deps: RepoMenusDeps) {}

  /** Why an entry that writes can't run now, `null` when it can. */
  get waiting(): string | null {
    return this.deps.session.busy ? "another action is running" : null;
  }

  /** As `waiting`, for what a stopped merge or rebase also blocks. */
  get blocked(): string | null {
    return this.waiting ?? this.deps.session.stopped;
  }

  /** As `blocked`, but not in a rebase paused to edit a commit: staging is what it's for. */
  get conflicted(): string | null {
    return this.waiting ?? (this.deps.conflicts.view ? this.deps.session.stopped : null);
  }

  /** Merging a commit from the history into the checked-out branch: by its branches, else by id. */
  mergeItems = (row: Row): MenuItem[] => {
    const { session, nav } = this.deps;
    if (row.wip || row.stash != null || session.status?.head.kind !== "branch") {
      return [];
    }
    const into = session.branchName;
    const why = this.waiting ?? session.stopped ?? (row.place === "elsewhere" ? null : `already in ${into}`);
    const names = row.labels.flatMap((l) =>
      (l.kind === "branch" && !l.current) || l.kind === "remote" ? [l.name] : [],
    );
    if (names.length === 0) {
      return [{ label: `Merge into ${into}…`, why, run: () => nav.openMerge(row.id, `commit ${row.shortId}`) }];
    }
    return names.map((name) => ({ label: `Merge ${name} into ${into}…`, why, run: () => nav.openMerge(name) }));
  };

  /** A commit's own actions: in its graph menu, and at the bottom of the commit view. */
  commitActions = (c: { id: string; shortId: string; subject: string }): { create: MenuItem[]; apply: MenuItem[] } => {
    const { session, nav } = this.deps;
    const waiting = this.waiting;
    const { stopped } = session;
    const headKind = session.status?.head.kind;
    return {
      create: [
        {
          label: "New branch here…",
          hint: "Ctrl+B",
          why: waiting,
          run: () => {
            nav.ask = { kind: "branch", mode: "create", at: c.id, atLabel: `${c.shortId} "${c.subject}"` };
          },
        },
        {
          label: "New tag here…",
          why: waiting,
          run: () => {
            nav.ask = { kind: "tag", target: c.id, targetLabel: `${c.shortId} "${c.subject}"` };
          },
        },
      ],
      apply: [
        {
          label: "Cherry-pick…",
          why: waiting ?? stopped,
          run: () => {
            nav.ask = { kind: "sequencer", op: "cherryPick", id: c.id, shortId: c.shortId, subject: c.subject };
          },
        },
        {
          label: "Revert…",
          why: waiting ?? stopped,
          run: () => {
            nav.ask = { kind: "sequencer", op: "revert", id: c.id, shortId: c.shortId, subject: c.subject };
          },
        },
        {
          label: `Reset ${session.branchName || "branch"} to here…`,
          why: waiting ?? (headKind === "branch" ? null : "no branch checked out"),
          run: () => {
            nav.ask = { kind: "reset", id: c.id, shortId: c.shortId, subject: c.subject };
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

  /** What the menus of branches, tags and stashes act with. */
  refs = (): RefMenuContext => {
    const { extras, nav, actions } = this.deps;
    return {
      current: extras.currentBranch?.name ?? null,
      remotes: extras.branchData?.remotes ?? [],
      waiting: this.waiting,
      blocked: this.blocked,
      ...refActions(nav, actions),
    };
  };

  /** The branches and tags of a history row, from its "+N". */
  openRefs = (row: Row, x: number, y: number) => {
    const { branchData, tagList } = this.deps.extras;
    this.deps.nav.checkoutMenu = { x, y, ...refsMenu(this.refs(), row.labels, branchData?.local ?? [], tagList) };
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
      return stashMenu(this.refs(), { id: row.id, index: row.stash, message: row.subject });
    }
    return { title: row.shortId, detail: row.subject, items: this.menuItems(row, x, y) };
  };

  menuItems = (row: Row, x: number, y: number): MenuItem[] => {
    const { extras, edits, nav, actions } = this.deps;
    const { create, apply } = this.commitActions(row);
    const edit = (edit: RowEdit, label: string, hint: string): MenuItem => ({
      label,
      hint,
      why: this.waiting ?? edits.blocked(row, edit),
      run: () => edits.edit(row, edit),
    });
    return grouped(
      [{ label: "Check out", hint: "Dbl-click", why: this.blocked, run: () => actions.checkoutRow(row, x, y) }, ...create],
      [
        edit("reword", isTip(row) ? "Reword" : "Reword…", "R"),
        edit("fixup", "Fixup into parent", "F"),
        edit("drop", "Drop", "D"),
        edit("plan", "Edit history from here…", "Shift+E"),
      ],
      [...this.mergeItems(row), ...apply],
      [
        {
          label: `Compare with ${extras.currentBranch?.name ?? "HEAD"}`,
          hint: "Ctrl+click",
          run: () => nav.openCompare(compareRev(row.id), nav.currentPoint()),
        },
        { label: "Compare with working copy", run: () => nav.openCompare(compareRev(row.id), WORKING_COPY) },
      ],
      [{ label: "Copy hash", hint: "Ctrl+C", run: () => actions.copyHash(row) }],
    );
  };
}
