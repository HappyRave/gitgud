import { rev as compareRev, WORKING_COPY } from "$lib/compare/points";
import type { FixId } from "$lib/errors";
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
import type { Conflicts } from "$lib/merge/conflicts.svelte";
import type { HistoryEdits } from "$lib/plan/edits.svelte";
import { toggleSplit } from "$lib/prefs.svelte";
import { repoName } from "$lib/text";
import type { RepoActions } from "./actions.svelte";
import type { RepoExtras } from "./extras.svelte";
import type { RepoNavigation } from "./navigation.svelte";
import type { PaletteRepoActions } from "./palette";
import type { RepoSession } from "./session.svelte";

export interface RepoCommandsDeps {
  session: RepoSession;
  conflicts: Conflicts;
  extras: RepoExtras;
  edits: HistoryEdits;
  nav: RepoNavigation;
  actions: RepoActions;
  getActive: () => boolean;
  getSuspended: () => boolean;
  openFind: () => void;
}

type CommandName = "fetch" | "pull" | "push" | "stash" | "undo" | "redo" | "newBranch" | "switchBranch" | "find" | "sidebar";

/** The commands shared by the toolbar, the keys and the palette: when each may run, and running it. */
export class RepoCommands {
  /**
   * What the toolbar, the keys and the palette may run now: one rule per command, the strictest
   * any of them had. Undo / redo are the exception (Max, 2026-11-30): they queue while busy, and
   * with nothing to undo git's reason shows in the banner.
   */
  can = $derived.by<Record<CommandName, boolean>>(() => {
    const { session, conflicts, extras, edits, nav } = this.deps;
    const opened = !!session.opened;
    const pulling = session.fetching?.op === "pull";
    const conflicted = !!conflicts.view;
    const planning = !!edits.planning;
    // A network action while another runs queues behind it in the backend (R19).
    const remote = opened && !session.writing && !conflicted && !planning;
    return {
      fetch: opened,
      pull: remote && !!extras.currentBranch?.upstream,
      push: remote && session.status?.head.kind === "branch",
      stash: opened && !session.busy && !conflicted && !planning && !!session.status?.entries.length,
      undo: opened && !planning && !pulling,
      redo: opened && !planning && !pulling,
      newBranch: opened && !conflicted && !planning,
      switchBranch: opened && !!extras.branchData && !conflicted && !planning && !session.rebasing,
      find: opened && !conflicted && !nav.comparing,
      sidebar: opened && nav.layout !== "full",
    };
  });

  private readonly commands: Record<CommandName, () => void> = {
    fetch: () => this.deps.actions.startFetch(),
    pull: () => this.deps.actions.startPull("auto", false),
    push: () => this.deps.nav.openPush(),
    stash: () => this.deps.nav.openStash(),
    undo: () => this.deps.actions.revert("undo"),
    redo: () => this.deps.actions.revert("redo"),
    newBranch: () => this.deps.nav.newBranchHere(),
    switchBranch: () => {
      this.deps.nav.pickingBranch = !this.deps.nav.pickingBranch;
    },
    find: () => this.deps.openFind(),
    sidebar: () => {
      this.deps.nav.sideOpen = !this.deps.nav.sideOpen;
    },
  };

  constructor(private readonly deps: RepoCommandsDeps) {}

  run = (name: CommandName) => {
    if (this.can[name]) {
      this.commands[name]();
    }
  };

  runFetch = () => this.run("fetch");
  runPull = () => this.run("pull");
  runPush = () => this.run("push");
  runStash = () => this.run("stash");
  runUndo = () => this.run("undo");
  runRedo = () => this.run("redo");
  pickBranch = () => this.run("switchBranch");
  toggleSidebar = () => this.run("sidebar");

  handleErrorFix = (fix: FixId) => {
    const { session, conflicts, nav, actions } = this.deps;
    if (!session.opened) {
      return;
    }
    if (fix === "fetch" || fix === "fetchPrune") {
      void actions.startFetch(fix === "fetchPrune");
    } else if (fix === "pull") {
      void actions.startPull("auto", false);
    } else if (fix === "stash") {
      nav.openStash();
    } else if (fix === "settings") {
      nav.openSettings();
    } else if (fix === "abortMerge") {
      if (session.rebasing) {
        void conflicts.stepRebase("abort");
      } else if (session.sequencer) {
        void conflicts.stepSequencer("abort");
      } else {
        conflicts.abortMerge();
      }
    }
  };

  private readonly commandKeys: [(event: KeyboardEvent) => boolean, CommandName][] = [
    [isFetchKey, "fetch"],
    [isPullKey, "pull"],
    [isPushKey, "push"],
    [isNewBranchKey, "newBranch"],
    [isSwitchBranchKey, "switchBranch"],
    [isFindKey, "find"],
    [isSidebarKey, "sidebar"],
  ];

  handleKeydown = (event: KeyboardEvent) => {
    const { session, nav } = this.deps;
    if (!this.deps.getActive() || this.deps.getSuspended() || nav.dialogOpen || !session.opened) {
      return;
    }
    const pane = paneKey(event);
    if (pane) {
      event.preventDefault();
      nav.showPane(pane);
      return;
    }
    for (const [matches, name] of this.commandKeys) {
      if (matches(event)) {
        event.preventDefault();
        this.run(name);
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
      nav.cyclePanes(event.shiftKey ? -1 : 1);
      return;
    }
    if (event.key === "Escape") {
      if (nav.sideOpen) {
        nav.sideOpen = false;
      } else if (!inTextField(event.target)) {
        nav.back();
      }
      return;
    }
    const kind = opLogKey(event);
    if (kind) {
      event.preventDefault();
      // A held Ctrl+Z would queue dozens of undos.
      if (!event.repeat) {
        this.run(kind);
      }
    }
  };

  getPaletteContext = (): { repoId: number; repoName: string; actions: PaletteRepoActions } | null => {
    const { session, conflicts, extras, nav, actions } = this.deps;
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
        canBranchOps: !session.busy && !conflicts.view,
        onfetch: this.runFetch,
        onpull: this.runPull,
        onpush: this.runPush,
        onstash: this.runStash,
        onundo: this.runUndo,
        onredo: this.runRedo,
        onnewbranch: () => this.run("newBranch"),
        onfind: () => this.run("find"),
        onsidebar: this.can.sidebar ? this.toggleSidebar : undefined,
        oncheckout: actions.guardedCheckout,
        onmerge: nav.openMerge,
        onrebase: nav.openRebase,
        ondeletebranch: actions.deleteBranch,
        onoplog: nav.toggleOpLog,
        oncreatetag: nav.openTagCreate,
        onoptimizegraph: actions.optimizeCommitGraph,
        onlfsdownloads: nav.openLfsDownloads,
        launch: launchItems(opened.root, null, session.reportError),
        oncompare: () =>
          nav.openCompare(
            nav.currentPoint(),
            extras.currentBranch?.upstream ? compareRev(extras.currentBranch.upstream) : WORKING_COPY,
          ),
      },
    };
  };
}
