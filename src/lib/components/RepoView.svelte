<script lang="ts">
  import { onDestroy, onMount, tick } from "svelte";
  import { fade, slide } from "svelte/transition";
  import {
    gitInfo,
    onOverlapChanged,
    onRepoChanged,
    onTaskProgress,
    onUnityScenes,
    previewRows,
    setWindowTitle,
    type Opened,
    type RepoState,
  } from "$lib/api";
  import type { PaletteRepoActions } from "$lib/components/CommandPalette.svelte";
  import BranchPicker from "$lib/components/BranchPicker.svelte";
  import CompareView from "$lib/components/CompareView.svelte";
  import ContextMenu from "$lib/components/ContextMenu.svelte";
  import ErrorBanner from "$lib/components/ErrorBanner.svelte";
  import type { FindHits } from "$lib/components/FindBar.svelte";
  import Graph from "$lib/components/Graph.svelte";
  import HistoryHeader from "$lib/components/HistoryHeader.svelte";
  import RepoBanners from "$lib/components/RepoBanners.svelte";
  import PaneGuard from "$lib/components/PaneGuard.svelte";
  import RepoConflictPane from "$lib/components/RepoConflictPane.svelte";
  import RepoDialogs from "$lib/components/RepoDialogs.svelte";
  import RepoHeadsUp from "$lib/components/RepoHeadsUp.svelte";
  import RepoInspector from "$lib/components/RepoInspector.svelte";
  import RepoToolbar from "$lib/components/RepoToolbar.svelte";
  import Sidebar from "$lib/components/Sidebar.svelte";
  import Splitter from "$lib/components/Splitter.svelte";
  import StatusStrip from "$lib/components/StatusStrip.svelte";
  import JobsDrawer from "$lib/components/jobs/JobsDrawer.svelte";
  import { jobCenter } from "$lib/jobs/center.svelte";
  import { LayoutMorph } from "$lib/layoutMorph";
  import { LfsFollow } from "$lib/lfs/follow.svelte";
  import { listenWhileMounted } from "$lib/listen";
  import { Conflicts } from "$lib/merge/conflicts.svelte";
  import { morphOnChange } from "$lib/morphOnChange.svelte";
  import { FOLD_MS, foldEase, reducedMotion } from "$lib/motion";
  import { OverlapWatch } from "$lib/overlap/watch.svelte";
  import { HistoryEdits } from "$lib/plan/edits.svelte";
  import { graphOrderOp, prefs, setPaneSize } from "$lib/prefs.svelte";
  import { RepoActions, setRepoActions } from "$lib/repo/actions.svelte";
  import { setRepoProgress } from "$lib/repo/activity";
  import { attachRepoEffects, RepoExtras } from "$lib/repo/extras.svelte";
  import { openQueue, type OpenTicket } from "$lib/repo/openQueue";
  import { clampHistory, clampInspector, clampSidebar, measuredHistoryH, measuredInspectorW, measuredSidebarW } from "$lib/repo/paneSizing";
  import { RepoSession } from "$lib/repo/session.svelte";
  import { repoName } from "$lib/text";
  import { ReactiveHold } from "$lib/hold.svelte";
  import { settleLayout, TIGHT_STACK_BELOW, type BodyLayout } from "$lib/windowFit";
  import { windowSize } from "$lib/windowSize.svelte";

  let {
    path,
    active = true,
    suspended = false,
    git,
    onopenother,
    onstatuschange,
    onopenfail,
    onopensettings,
  }: {
    path: string;
    active?: boolean;
    suspended?: boolean;
    git: ReturnType<typeof gitInfo>;
    onopenother: () => void;
    onstatuschange?: (dirtyCount: number) => void;
    onopenfail?: (message: string) => void;
    /** `section`: the id of the one to show. */
    onopensettings?: (section?: string) => void;
  } = $props();

  let rootEl = $state<HTMLElement | null>(null);
  let bodyEl = $state<HTMLElement | null>(null);
  let inspEl = $state<HTMLElement | null>(null);
  let dragStartSidebar = 210;
  let dragStartInspector = 420;
  let dragStartHistory = 300;

  // Derived, not written from an effect: a write mid-flush reaches clean branches (`data-layout`) only
  // after the morph's `$effect` has measured, so the panes would jump instead of gliding.
  let settled: BodyLayout | null = null;
  const layout = $derived((settled = settleLayout(settled, windowSize.width, windowSize.height)));
  const shortWindow = new ReactiveHold(TIGHT_STACK_BELOW, () => windowSize.height);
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
  let findHits = $state<FindHits | null>(null);
  let historyHeader = $state<ReturnType<typeof HistoryHeader> | null>(null);
  let graph = $state<ReturnType<typeof Graph> | null>(null);
  let inspectorRef = $state<ReturnType<typeof RepoInspector> | null>(null);

  $effect(() => {
    if (layout === "full") {
      sideOpen = false;
    }
  });

  const session = new RepoSession({
    before: (next, state) => actions.beforeShow(next, state),
    after: afterShow,
  });
  const conflicts = new Conflicts(session);
  const extras = new RepoExtras();
  const edits = new HistoryEdits(session, {
    currentBranch: () => extras.currentBranch,
    closeDetail: () => actions.closeDetail(),
    focusGraph: () => tick().then(() => graph?.focus()),
  });
  const watch = new OverlapWatch();
  const follow = new LfsFollow();
  const actions = new RepoActions({
    session,
    conflicts,
    extras,
    edits,
    watch,
    follow,
    getLayout: () => layout,
    getActive: () => active,
    getSuspended: () => suspended,
    openFind: () => {
      finding = true;
      void tick().then(() => historyHeader?.focusFind());
    },
    toggleSidebar: () => (sideOpen = !sideOpen),
    closeDrawerToInspector: () => {
      sideOpen = false;
      shownPane = "inspector";
    },
    isSideOpen: () => sideOpen,
    closeSidebar: () => (sideOpen = false),
    getShownPane: () => shownPane,
    setShownPane: (pane) => (shownPane = pane),
    revealRow: (row) => graph?.reveal(row),
    focusGraph: () => graph?.focus(),
    focusWorking: () => inspectorRef?.focusWorking(),
    focusCommit: () => inspectorRef?.focusCommit(),
    getRootEl: () => rootEl,
    onopensettings: (section) => onopensettings?.(section),
  });

  setRepoProgress({
    activity: (label, run) => session.activity(label, run),
    runLfs: (run) => session.runNetwork("lfs", run),
  });
  setRepoActions(actions);

  const opened = $derived(session.opened);
  /** The open repo's id: a primitive, so effects keyed on it don't re-run on every status read. */
  const repoId = $derived(session.id);
  const status = $derived(session.status);
  const merging = $derived(session.merging);
  const rebasing = $derived(session.rebasing);
  let branchPill = $state<HTMLElement>();
  const sequencer = $derived(session.sequencer);
  /** Bumped on every status read, so the shown diff reloads with it. */
  const revision = $derived(session.revision);
  const fetching = $derived(session.fetching);
  const pulling = $derived(fetching?.op === "pull");
  const busy = $derived(session.busy || pulling);
  // Writes and network runs are jobs, shown by the strip's job indicator.
  const stripBusy = $derived(session.loading || !!session.rebuilding || session.refreshing || !!session.activeActivity);
  const stripWorking = $derived(
    session.loading
      ? "Opening repository…"
      : session.rebuilding
        ? session.rebuilding
        : session.refreshing
          ? "Refreshing repository…"
          : (session.activeActivity ?? session.working),
  );
  /** A stopped merge, rebase step or cherry-pick: the conflict view replaces graph and inspector. */
  const conflicted = $derived(conflicts.view);
  const planning = $derived(edits.planning);
  /** The job whose failure the banner tells. */
  const failedJob = $derived(
    session.error ? jobCenter.jobs.find((j) => j.state === "failed" && j.repo === opened?.id && j.error?.trim() === session.error?.trim()) : undefined,
  );
  const tabSuspended = $derived(!active || suspended || actions.dialogOpen);

  morphOnChange(morph, () => (!active || conflicted || actions.comparing ? null : `${layout}|${layout === "switch" ? shownPane : ""}`));

  $effect(() => {
    if (actions.dialogOpen || actions.comparing) {
      sideOpen = false;
    }
  });

  attachRepoEffects({
    session,
    extras,
    watch,
    getActive: () => active,
    getConflicted: () => !!conflicted,
    getInspector: () => actions.inspector,
    getPushed: () => edits.done?.pushed,
    checkLfsFollow: (id) => actions.checkLfsFollow(id),
  });

  const windowTitle = $derived(opened ? `${repoName(opened.root)} · ${opened.root} — gitgud` : "gitgud");
  $effect(() => {
    if (active) {
      setWindowTitle(windowTitle).catch((err) => console.error("window title:", err));
    }
  });

  function afterShow(_next: Opened, state: RepoState) {
    if (extras.extrasRevision === 0 && active) {
      // The visible tab's first read: the side panes load at once, not after the settle delay.
      extras.extrasRevision = session.revision;
    }
    if (extras.extrasRefsRevision === 0 && active) {
      extras.extrasRefsRevision = session.refsRevision;
    }
    onstatuschange?.(state.status.entries.length);
  }

  export function getPaletteContext(): { repoId: number; repoName: string; actions: PaletteRepoActions } | null {
    return actions.getPaletteContext();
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
        extras.overlapBump++;
      }
    }),
  );
  listenWhileMounted(
    onUnityScenes((id) => {
      if (active && id === repoId) {
        actions.checkLfsFollow(id);
      }
    }),
  );
  listenWhileMounted(onTaskProgress((id, op, progress) => session.progress(id, op, progress)));

  let openTicket: OpenTicket | null = null;
  onMount(() => {
    openTicket = openQueue.open(active, () => session.load(path, onopenfail));
  });
  $effect(() => {
    if (active) {
      openTicket?.promote();
    }
  });
  onDestroy(() => {
    openTicket?.cancel();
    follow.destroy();
    session.destroy();
  });
</script>

<svelte:window onkeydown={actions.handleKeydown} />

<main class="app" bind:this={rootEl}>
  <RepoToolbar
    {path}
    root={opened?.root ?? null}
    {status}
    branchName={actions.branchName}
    currentBranch={extras.currentBranch}
    branchesLoaded={extras.branchData !== null}
    hasRemote={(extras.branchData?.remotes.length ?? 0) > 0}
    {rebasing}
    merging={!!merging}
    can={actions.can}
    {busy}
    {sideOpen}
    picking={actions.pickingBranch}
    bind:branchPill
    lastAction={session.lastAction}
    nextRedo={session.nextRedo}
    {onopenother}
  />

  {#if actions.pickingBranch && opened && extras.branchData && branchPill}
    <BranchPicker
      repoId={opened.id}
      branches={extras.branchData}
      anchor={branchPill}
      oncheckout={actions.guardedCheckout}
      oncheckoutremote={actions.checkoutRemoteBranch}
      onnewbranch={(name) => actions.openBranchCreate(undefined, name)}
      onclose={() => (actions.pickingBranch = false)}
    />
  {/if}

  {#snippet errorBanner()}
    {#if session.error}
      <ErrorBanner
        message={session.error}
        onfix={actions.handleErrorFix}
        retry={session.retry}
        instead={actions.heldSwitch}
        onlog={failedJob ? () => jobCenter.show(failedJob.id) : undefined}
        ondismiss={() => { session.error = null; }}
      />
    {/if}
  {/snippet}

  {#if opened && status}
    <RepoBanners {merging} {planning} {rebasing} {sequencer} branchName={actions.branchName} {conflicts} {busy} />
    {#if layout === "switch" && !conflicted && !actions.comparing}
      <div class="switchbar" role="tablist" aria-label="Pane" transition:slide={{ duration: slideMs(), easing: foldEase }}>
        <button role="tab" class="ghost" class:on={shownPane === "history"} aria-selected={shownPane === "history"} onclick={() => (shownPane = "history")}>History</button>
        <button role="tab" class="ghost" class:on={shownPane === "inspector"} aria-selected={shownPane === "inspector"} onclick={() => (shownPane = "inspector")}>
          {#if planning}Plan{:else if actions.detail}Details{:else if actions.inspector === "oplog"}Op log{:else}Changes <span class="n">{status.entries.length}</span>{/if}
        </button>
      </div>
    {/if}
    <div
      class="body"
      bind:this={bodyEl}
      class:merging={!!conflicted || !!actions.comparing}
      class:side-open={sideOpen}
      class:tight={layout === "stack" && shortWindow.value}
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
        <PaneGuard what="The sidebar" class="side">
          <Sidebar
            repoId={opened.id}
            revision={extras.extrasRefsRevision}
            {active}
            {busy}
            refreshingLocks={extras.refreshingLocks}
            bind:data={extras.branchData}
            bind:stashList={extras.stashList}
            stopped={conflicted ? session.stopped : null}
            selectedStash={actions.detail?.kind === "stash" ? actions.detail.index : null}
            proposals={extras.activeProposals}
            unreadable={extras.unreadableProposals}
            worktrees={extras.linkedWorktrees}
            stacks={extras.stackList}
            selectedProposal={actions.detail?.kind === "proposal" ? actions.detail.id : null}
            workingOpen={actions.inspector === "working" && !actions.detail && !planning && !edits.done}
            changesCount={status.entries.length}
            oplogOpen={actions.inspector === "oplog" && !actions.detail}
            lfsInfo={extras.lfs}
            locks={extras.locks}
            tags={extras.tagList}
          />
        </PaneGuard>
      </div>
      <Splitter
        orientation="vertical"
        label="Resize sidebar"
        class="side-split"
        onstart={() => (dragStartSidebar = measuredSidebarW(bodyEl))}
        ondrag={(d) => setPaneSize("sidebarWidth", clampSidebar(bodyEl, inspEl, !!conflicted, dragStartSidebar + d))}
        onstep={(d) => setPaneSize("sidebarWidth", clampSidebar(bodyEl, inspEl, !!conflicted, measuredSidebarW(bodyEl) + d))}
        onreset={() => setPaneSize("sidebarWidth", null)}
      />
      {#if conflicted}
        <PaneGuard what="The conflicts">
          <RepoConflictPane repoId={opened.id} merge={conflicted} {revision} {merging} {rebasing} {sequencer} {conflicts} {extras} {busy} suspended={tabSuspended} />
        </PaneGuard>
      {:else if actions.comparing}
        {@const { a, b, file, key } = actions.comparing}
        {#key key}
          <PaneGuard what="The comparison">
            <CompareView
              repoId={opened.id}
              {revision}
              {a}
              {b}
              {file}
              currentBranch={extras.currentBranch?.name ?? null}
              root={opened.root}
              onlaunchfail={actions.reportError}
              {busy}
              suspended={tabSuspended}
              ontake={actions.takeFromCompare}
              onclose={() => {
                actions.comparing = null;
                void tick().then(() => graph?.focus());
              }}
            />
          </PaneGuard>
        {/key}
      {:else}
        <section class="pane center" aria-label="History" data-pane="graph" bind:clientWidth={() => centerW, (w) => w > 0 && (centerW = w)}>
          <PaneGuard what="The history" of={opened.graphVersion}>
            <HistoryHeader
              bind:this={historyHeader}
              repoId={opened.id}
              graphVersion={opened.graphVersion}
              {centerW}
              bind:finding
              bind:hits={findHits}
              onfind={() => actions.command("find")}
              onreveal={(row) => graph?.reveal(row)}
              onclosefind={() => {
                finding = false;
                graph?.focus();
              }}
              onerror={actions.reportError}
            />
            {#key opened.id}
              {@const id = opened.id}
              <Graph
                bind:this={graph}
                repoId={id}
                rowCount={edits.preview?.rows ?? opened.rows}
                rows={edits.preview ? (start, count) => previewRows(id, start, count) : undefined}
                rowsVersion={`${opened.graphVersion}:${edits.preview?.version ?? 0}`}
                bind:selected={actions.selectedRow}
                onselect={actions.selectRow}
                oncopy={actions.copyHash}
                hits={finding ? findHits : null}
                fadedIds={extras.staleOriginIds}
                onedit={planning ? undefined : actions.editRow}
                onmenu={planning ? undefined : (row, x, y) => { actions.rowMenu = { row, x, y }; }}
                onrefs={planning ? undefined : actions.openRefs}
                oncompare={planning ? undefined : (ra, rb) => actions.openCompare(actions.rowPoint(ra), actions.rowPoint(rb))}
                renaming={edits.renaming}
                onrename={(subject) => edits.rename(subject)}
                onopen={layout === "switch" ? () => (shownPane = "inspector") : undefined}
                oncheckout={planning ? undefined : actions.checkoutRow}
              />
            {/key}
          </PaneGuard>
        </section>
        {#if layout === "stack"}
          <Splitter
            orientation="horizontal"
            label="Resize history"
            onstart={() => (dragStartHistory = measuredHistoryH(bodyEl))}
            ondrag={(d) => setPaneSize("stackHistoryHeight", clampHistory(bodyEl, dragStartHistory + d))}
            onstep={(d) => setPaneSize("stackHistoryHeight", clampHistory(bodyEl, measuredHistoryH(bodyEl) + d))}
            onreset={() => setPaneSize("stackHistoryHeight", null)}
          />
        {:else}
          <Splitter
            orientation="vertical"
            label="Resize inspector"
            class="insp-split"
            onstart={() => (dragStartInspector = measuredInspectorW(inspEl))}
            ondrag={(d) => setPaneSize("inspectorWidth", clampInspector(bodyEl, layout, dragStartInspector - d))}
            onstep={(d) => setPaneSize("inspectorWidth", clampInspector(bodyEl, layout, measuredInspectorW(inspEl) - d))}
            onreset={() => setPaneSize("inspectorWidth", null)}
          />
        {/if}
        <aside class="pane inspector" bind:this={inspEl} data-pane="inspector">
          <RepoInspector
            bind:this={inspectorRef}
            {opened}
            {status}
            {layout}
            {revision}
            {busy}
            suspended={tabSuspended}
            {finding}
            findQuery={findHits?.query ?? null}
            {session}
            {edits}
            {extras}
            {watch}
          />
        </aside>
      {/if}
      {#if !conflicted && !actions.comparing}
        <RepoHeadsUp {watch} {follow} midway={!!(planning || merging || rebasing || sequencer)} busy={busy || !!fetching} />
      {/if}
      {#if session.error}
        <div class="errslot">{@render errorBanner()}</div>
      {/if}
    </div>
    {#if actions.rowMenu}
      <ContextMenu
        x={actions.rowMenu.x}
        y={actions.rowMenu.y}
        {...actions.rowMenuContent(actions.rowMenu.row, actions.rowMenu.x, actions.rowMenu.y)}
        onclose={() => {
          actions.rowMenu = null;
        }}
      />
    {/if}
    {#if actions.checkoutMenu}
      <ContextMenu
        {...actions.checkoutMenu}
        onclose={() => {
          actions.checkoutMenu = null;
        }}
      />
    {/if}
    <!-- A hidden tab's dialog waits for its tab: it would hold the app's keys unseen. -->
    {#if active}
      <PaneGuard what="This dialog" onclose={() => (actions.ask = null)}>
        <RepoDialogs
          bind:ask={actions.ask}
          repoId={opened.id}
          repoName={repoName(opened.root)}
          branchName={actions.branchName}
          {status}
          {busy}
          locksSupported={extras.locksSupported}
          on={actions.dialogActions}
        />
      </PaneGuard>
    {/if}
  {:else}
    {@render errorBanner()}
    <div class="start empty">
      {#if session.loading}
        <b>Opening…</b>
      {:else}
        <b>gitgud</b>
        <span>Open a repository to see its history and changes.</span>
      {/if}
    </div>
  {/if}

  {#if active && jobCenter.open}
    <PaneGuard what="The jobs" class="jobs-broken">
      <JobsDrawer />
    </PaneGuard>
  {/if}
  <StatusStrip
    {repoId}
    root={opened?.root ?? null}
    busy={stripBusy}
    working={stripWorking}
    notice={session.notice}
    upstreamLine={actions.upstreamLine}
    radar={watch.radar}
    {active}
    {git}
    {onopensettings}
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
    z-index: var(--z-drawer);
    width: min(280px, calc(100% - 48px));
    box-shadow: var(--shadow-drawer);
    transform: translateX(-105%);
    visibility: hidden;
    transition:
      transform var(--fold),
      visibility 0s var(--fold);
  }
  .body.side-open > .contents > :global(.side) {
    transform: none;
    visibility: visible;
    transition: transform var(--fold);
  }
  .app > :global(.jobs-broken) {
    flex: none;
    border-top: 1px solid var(--line);
  }
  /* Over the headers of the panes beside the sidebar: an error moves nothing under the pointer. */
  .errslot {
    position: absolute;
    top: 0;
    left: 0;
    right: 0;
    grid-row: 1;
    grid-column: 1 / -1;
    z-index: var(--z-toast);
    box-shadow: var(--shadow-pop);
  }
  .body[data-layout="full"] > .errslot {
    grid-column-start: 3;
  }
  .scrim {
    position: absolute;
    inset: 0;
    z-index: var(--z-drawer-scrim);
    background: var(--scrim-soft);
  }
  .body[data-layout="drawer"] {
    grid-template-columns: minmax(200px, 1fr) 5px minmax(280px, var(--insp-w));
  }
  .body[data-layout="stack"] {
    grid-template-columns: minmax(0, 1fr);
    grid-template-rows: minmax(80px, var(--hist-h, 42%)) 5px minmax(0, 1fr);
  }
  /* The history's header and three rows; the working copy keeps what it can't do without. */
  .body.tight {
    grid-template-rows: minmax(80px, var(--hist-h, 108px)) 5px minmax(0, 1fr);
  }
  .body.tight :global(.wc > .ph),
  .body.tight :global(.wc .chips) {
    display: none;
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
  .contents {
    display: contents;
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
