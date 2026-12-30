import { tick } from "svelte";
import { graphRowOf, type ComparePoint, type Opened, type RepoState, type Row, type Side, type Status } from "$lib/api";
import { rev as compareRev, WORKING_COPY } from "$lib/compare/points";
import type { paneKey } from "$lib/keys";
import type { OpenMenu } from "$lib/menu";
import type { HistoryEdits } from "$lib/plan/edits.svelte";
import type { BodyLayout } from "$lib/windowFit";
import { detailCommit, type Detail, type ProposalFocus, type StashRef } from "./detail";
import type { Ask } from "./dialogs";
import type { RepoExtras } from "./extras.svelte";
import type { RepoSession } from "./session.svelte";

export interface RepoNavigationDeps {
  session: RepoSession;
  extras: RepoExtras;
  edits: HistoryEdits;
  getLayout: () => BodyLayout;
  getRootEl: () => HTMLElement | null;
  revealRow: (row: number) => void;
  focusGraph: () => void;
  focusWorking: () => void;
  focusCommit: () => void;
  onopensettings?: (section?: string) => void;
}

function hasSide(s: Status, filePath: string, side: Side): boolean {
  const entry = s.entries.find((e) => e.path === filePath);
  return side === "staged" ? !!entry?.index : !!entry && (!!entry.worktree || entry.kind === "untracked");
}

/** What a repo tab shows: the selection, the open detail, dialog or menu, and the pane in front. */
export class RepoNavigation {
  /** The sidebar drawer of a narrow window. */
  sideOpen = $state(false);
  /** The pane a narrow, short window shows. */
  shownPane = $state<"history" | "inspector">("history");
  detail = $state.raw<Detail | null>(null);
  selectedRow = $state<number | null>(null);
  selectedCommit = $derived(detailCommit(this.detail));
  selectedFile = $state<{ path: string; side: Side } | null>(null);
  comparing = $state.raw<{ a: ComparePoint; b: ComparePoint; file: string | null; key: number } | null>(null);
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

  private compareKey = 0;
  private keepSeq = 0;
  /** Bumped by whatever picks a row or asks for one, so an older ask's answer doesn't move the selection. */
  private pickSeq = 0;

  constructor(private readonly deps: RepoNavigationDeps) {}

  get layout(): BodyLayout {
    return this.deps.getLayout();
  }

  closeDetail = () => {
    this.detail = null;
    this.selectedRow = null;
  };

  fromDrawer = <A extends unknown[]>(run: (...args: A) => void) => {
    return (...args: A) => {
      this.sideOpen = false;
      this.shownPane = "inspector";
      run(...args);
    };
  };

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
  };

  private keepDetail(id: number) {
    const mine = ++this.keepSeq;
    this.selectedRow = null;
    if (this.detail?.kind === "stash") {
      this.detail = null;
    }
    const commitId = this.selectedCommit;
    if (!commitId) {
      return;
    }
    graphRowOf(id, commitId).then(
      (row) => {
        if (mine !== this.keepSeq || this.selectedCommit !== commitId) {
          return;
        }
        if (row != null) {
          this.selectedRow = row;
        } else {
          this.closeDetail();
        }
      },
      (err) => {
        if (mine !== this.keepSeq || this.selectedCommit !== commitId || !this.deps.session.current(id)) {
          return;
        }
        console.error("find the open commit:", err);
        this.closeDetail();
      },
    );
  }

  newBranchHere = () => {
    this.ask = { kind: "branch", mode: "create", at: this.selectedCommit, atLabel: this.selectedCommit?.slice(0, 7) ?? null };
  };

  newBranchFromDetached = () => {
    this.ask = { kind: "branch", mode: "create", at: null, atLabel: `detached HEAD (${this.deps.session.branchName})` };
  };

  /** `file`: the one whose diff shows first. */
  openCompare = (a: ComparePoint, b: ComparePoint, file: string | null = null) => {
    this.rowMenu = null;
    this.comparing = { a, b, file, key: ++this.compareKey };
  };

  rowPoint = (row: Row): ComparePoint => (row.wip ? WORKING_COPY : compareRev(row.id));

  /** The checked-out branch, else HEAD: the other side of every "Compare with current". */
  currentPoint = (): ComparePoint => compareRev(this.deps.extras.currentBranch?.name ?? "HEAD");

  toggleOpLog = () => {
    this.inspector = this.inspector === "oplog" ? "working" : "oplog";
    this.closeDetail();
  };

  openMerge = (rev: string, label = rev) => {
    this.ask = { kind: "merge", rev, label };
  };

  openRebase = (branch: string) => {
    this.ask = { kind: "rebase", onto: branch };
  };

  openPush = (initialForce = false) => {
    this.ask = { kind: "push", initialForce };
  };

  openLfsDownloads = () => {
    this.ask = { kind: "lfs" };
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

  compareWithHead = (path?: string) => {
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

  openDeleteRemoteTag = (remote: string, tag: string) => {
    this.ask = { kind: "deleteRemoteTag", remote, tag };
  };

  openTagCreate = () => {
    this.ask = { kind: "tag", target: this.selectedCommit, targetLabel: this.selectedCommit?.slice(0, 7) ?? null };
  };

  compareBranch = (branch: string) => {
    this.openCompare(this.currentPoint(), compareRev(branch));
  };

  compareTag = (tag: string) => {
    this.openCompare(compareRev(tag), this.currentPoint());
  };

  inspectCommit = (commitId: string) => {
    const { session } = this.deps;
    this.inspector = "working";
    this.detail = { kind: "commit", id: commitId };
    const mine = ++this.pickSeq;
    if (!session.opened) {
      return;
    }
    const id = session.opened.id;
    // The graph scrolls to it and selects it too; a commit the graph doesn't show stays open unselected.
    graphRowOf(id, commitId).then(
      (row) => {
        if (mine === this.pickSeq && row != null && session.current(id) && this.selectedCommit === commitId) {
          this.deps.revealRow(row);
        }
      },
      (err) => {
        if (mine === this.pickSeq) {
          console.error("find the picked commit:", err);
        }
      },
    );
  };

  openFileInspect = (path: string, mode: "history" | "blame") => {
    this.detail = { kind: "file", path, mode, rev: null, from: this.selectedCommit };
  };

  openFileHistory = (path: string) => this.openFileInspect(path, "history");
  openFileBlame = (path: string) => this.openFileInspect(path, "blame");

  /** `focus`: the control of its view to go to. */
  showProposal = (id: string, focus?: ProposalFocus) => {
    this.pickSeq++;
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
    this.sideOpen = false;
    this.shownPane = "history";
    const mine = ++this.pickSeq;
    graphRowOf(id, commitId).then(
      (row) => {
        if (mine === this.pickSeq && session.current(id)) {
          if (row == null) {
            session.notice = "It isn't in the history";
          } else {
            this.deps.revealRow(row);
          }
        }
      },
      (err) => {
        if (mine === this.pickSeq) {
          session.reportError(err);
        }
      },
    );
  };

  goToCommit = () => {
    this.openWorkingFromDrawer();
    void tick().then(() => this.deps.focusCommit());
  };

  openSettings = (section?: string) => this.deps.onopensettings?.(section);

  selectTagFromDrawer = this.fromDrawer((id: string) => this.inspectCommit(id));
  selectProposalFromDrawer = this.fromDrawer((id: string) => this.showProposal(id));
  selectStashFromDrawer = this.fromDrawer(({ id, index }: StashRef) => {
    this.pickSeq++;
    this.detail = { kind: "stash", id, index };
    this.deps.edits.done = null;
  });
  openWorkingFromDrawer = this.fromDrawer(() => {
    this.inspector = "working";
    this.deps.edits.done = null;
    this.closeDetail();
  });
  toggleOpLogFromDrawer = this.fromDrawer(() => this.toggleOpLog());

  selectRow = (row: Row | null) => {
    if (this.deps.edits.planning) {
      return;
    }
    this.pickSeq++;
    if (row?.proposal) {
      this.detail = { kind: "proposal", id: row.proposal };
    } else if (row?.stash != null) {
      this.detail = { kind: "stash", id: row.id, index: row.stash };
    } else {
      this.detail = row && !row.wip ? { kind: "commit", id: row.id } : null;
      if (row?.wip) {
        this.inspector = "working";
      }
    }
    this.deps.edits.done = null;
  };

  showPane(pane: NonNullable<ReturnType<typeof paneKey>>) {
    if (this.layout === "switch") {
      this.shownPane = pane === "graph" ? "history" : "inspector";
    }
    if (pane === "graph") {
      void tick().then(() => this.deps.focusGraph());
      return;
    }
    this.inspector = pane;
    this.closeDetail();
    this.deps.edits.done = null;
    if (pane === "working") {
      void tick().then(() => this.deps.focusWorking());
    }
  }

  /** Escape: leaves what's shown on top, one thing at a time. */
  back() {
    const { edits } = this.deps;
    if (this.layout === "switch" && this.shownPane === "inspector") {
      this.shownPane = "history";
      this.closeDetail();
    } else if (this.detail) {
      this.closeDetail();
    } else if (edits.done) {
      edits.done = null;
    } else if (this.inspector === "oplog") {
      this.inspector = "working";
    }
  }

  cyclePanes(step: number) {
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
}
