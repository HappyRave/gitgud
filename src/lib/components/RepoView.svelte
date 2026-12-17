<script lang="ts">
  import { onDestroy, onMount, tick, untrack } from "svelte";
  import { fade, slide } from "svelte/transition";
  import {
    gitInfo,
    hideRepo,
    previewRows,
    setWindowTitle,
    showRepo,
    type Opened,
    type RepoState,
  } from "$lib/api";
  import type { PaletteRepoActions } from "$lib/components/CommandPalette.svelte";
  import { LazyComponent } from "$lib/lazy.svelte";
  import BranchPicker from "$lib/components/BranchPicker.svelte";
  import ContextMenu from "$lib/components/ContextMenu.svelte";
  import ErrorBanner from "$lib/components/ErrorBanner.svelte";
  import type { FindHits } from "$lib/components/FindBar.svelte";
  import Graph from "$lib/components/Graph.svelte";
  import HistoryHeader from "$lib/components/HistoryHeader.svelte";
  import RepoBanners from "$lib/components/RepoBanners.svelte";
  import PaneGuard from "$lib/components/PaneGuard.svelte";
  import RepoDialogs from "$lib/components/RepoDialogs.svelte";
  import RepoHeadsUp from "$lib/components/RepoHeadsUp.svelte";
  import RepoInspector from "$lib/components/RepoInspector.svelte";
  import RepoToolbar from "$lib/components/RepoToolbar.svelte";
  import Sidebar from "$lib/components/Sidebar.svelte";
  import Splitter from "$lib/components/Splitter.svelte";
  import StatusStrip from "$lib/components/StatusStrip.svelte";
  import JobsDrawer from "$lib/components/jobs/JobsDrawer.svelte";
  import type { Failure } from "$lib/failure";
  import { jobCenter } from "$lib/jobs/center.svelte";
  import { LayoutMorph } from "$lib/layoutMorph";
  import { LfsFollow } from "$lib/lfs/follow.svelte";
  import { Conflicts } from "$lib/merge/conflicts.svelte";
  import { morphOnChange } from "$lib/morphOnChange.svelte";
  import { FOLD_MS, foldEase, reducedMotion } from "$lib/motion";
  import { OverlapWatch } from "$lib/overlap/watch.svelte";
  import { HistoryEdits } from "$lib/plan/edits.svelte";
  import { graphOrderOp, prefs, setPaneSize } from "$lib/prefs.svelte";
  import { RepoActions } from "$lib/repo/actions.svelte";
  import { setRepoProgress } from "$lib/repo/activity";
  import { RepoCommands } from "$lib/repo/commands.svelte";
  import { setRepoTab } from "$lib/repo/context";
  import { acquireRepoEvents, registerRepo } from "$lib/repo/events";
  import { attachRepoEffects, RepoExtras } from "$lib/repo/extras.svelte";
  import { RepoMenus } from "$lib/repo/menus";
  import { RepoNavigation } from "$lib/repo/navigation.svelte";
  import { showNews } from "$lib/repo/news";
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
    onopenfail?: (error: Failure) => void;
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
      nav.sideOpen = false;
    }
  });

  const session = new RepoSession({
    before: (next, state) => {
      nav.beforeShow(next, state);
      conflicts.beforeShow(next, state);
    },
    after: afterShow,
  });
  const conflicts = new Conflicts(session);
  const extras = new RepoExtras();
  const edits = new HistoryEdits(session, {
    currentBranch: () => extras.currentBranch,
    closeDetail: () => nav.closeDetail(),
    focusGraph: () => tick().then(() => graph?.focus()),
  });
  const watch = new OverlapWatch();
  const follow = new LfsFollow();
  const nav = new RepoNavigation({
    session,
    extras,
    edits,
    getLayout: () => layout,
    getRootEl: () => rootEl,
    revealRow: (row) => graph?.reveal(row),
    focusGraph: () => graph?.focus(),
    focusWorking: () => inspectorRef?.focusWorking(),
    focusCommit: () => inspectorRef?.focusCommit(),
    onopensettings: (section) => onopensettings?.(section),
  });
  const actions = new RepoActions({ session, conflicts, extras, edits, watch, follow, nav });
  const commands = new RepoCommands({
    session,
    conflicts,
    extras,
    edits,
    nav,
    actions,
    getActive: () => active,
    getSuspended: () => suspended,
    openFind: () => {
      finding = true;
      void tick().then(() => historyHeader?.focusFind());
    },
  });
  const menus = new RepoMenus({ session, conflicts, extras, edits, nav, actions, commands });

  setRepoProgress({
    activity: (label, run) => session.activity(label, run),
    runLfs: (run) => session.runNetwork("lfs", run),
  });
  setRepoTab({ session, nav, actions, commands, menus, getActive: () => active });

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
  const busy = $derived(session.busy);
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
  const failedJob = $derived(jobCenter.get(session.error?.job ?? null));
  const tabSuspended = $derived(!active || suspended || nav.dialogOpen);

  const comparePane = new LazyComponent("CompareView", () => import("$lib/components/CompareView.svelte"));
  const conflictPane = new LazyComponent("RepoConflictPane", () => import("$lib/components/RepoConflictPane.svelte"));
  $effect(() => {
    if (conflicted) {
      conflictPane.load();
    } else if (nav.comparing) {
      comparePane.load();
    }
  });

  morphOnChange(morph, () => (!active || conflicted || nav.comparing ? null : `${layout}|${layout === "switch" ? nav.shownPane : ""}`));

  $effect(() => {
    if (nav.dialogOpen || nav.comparing) {
      nav.sideOpen = false;
    }
  });

  attachRepoEffects({
    session,
    extras,
    getActive: () => active,
    getInspector: () => nav.inspector,
    getPushed: () => edits.done?.pushed,
  });

  $effect(() => {
    const id = repoId;
    if (id === null) {
      return;
    }
    return registerRepo(id, {
      onChanged: (changes) => {
        if (active) {
          void session.outsideChange(id);
        } else {
          session.changedWhileHidden(id);
          if (changes !== null) {
            onstatuschange?.(changes);
          }
        }
      },
      onNews: (news) => showNews(news, { session, extras, watch, follow, download: actions.downloadForScenes }),
    });
  });

  $effect(() => {
    const id = repoId;
    if (!active || id === null) {
      return;
    }
    showRepo(id, prefs.lfsPrefetch).catch((err) => console.error("show repo:", err));
    return () => {
      hideRepo(id).catch((err) => console.error("hide repo:", err));
    };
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
    return commands.getPaletteContext();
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

  $effect(() => {
    if (active) {
      untrack(() => session.shown());
    }
  });

  let openTicket: OpenTicket | null = null;
  let releaseRepoEvents: (() => void) | null = null;
  onMount(() => {
    releaseRepoEvents = acquireRepoEvents();
    openTicket = openQueue.open(active, () => session.load(path, onopenfail));
  });
  $effect(() => {
    if (active) {
      openTicket?.promote();
    }
  });
  onDestroy(() => {
    releaseRepoEvents?.();
    releaseRepoEvents = null;
    openTicket?.cancel();
    session.destroy();
  });
</script>

<svelte:window onkeydown={commands.handleKeydown} />

<main class="app" bind:this={rootEl}>
  <RepoToolbar
    {path}
    root={opened?.root ?? null}
    {status}
    branchName={session.branchName}
    currentBranch={extras.currentBranch}
    branchesLoaded={extras.branchData !== null}
    hasRemote={(extras.branchData?.remotes.length ?? 0) > 0}
    {rebasing}
    merging={!!merging}
    can={commands.can}
    {busy}
    sideOpen={nav.sideOpen}
    picking={nav.pickingBranch}
    bind:branchPill
    lastAction={session.lastAction}
    nextRedo={session.nextRedo}
    {onopenother}
  />

  {#if nav.pickingBranch && opened && extras.branchData && branchPill}
    <BranchPicker
      repoId={opened.id}
      branches={extras.branchData}
      anchor={branchPill}
      oncheckout={actions.guardedCheckout}
      oncheckoutremote={actions.checkoutRemoteBranch}
      onnewbranch={(name) => nav.openBranchCreate(undefined, name)}
      onclose={() => (nav.pickingBranch = false)}
    />
  {/if}

  {#snippet errorBanner()}
    {#if session.error}
      <ErrorBanner
        error={session.error}
        onfix={commands.handleErrorFix}
        retry={session.retry}
        instead={actions.heldSwitch}
        onlog={failedJob ? () => jobCenter.show(failedJob.id) : undefined}
        ondismiss={() => { session.error = null; }}
      />
    {/if}
  {/snippet}

  {#if opened && status}
    <RepoBanners {merging} {planning} {rebasing} {sequencer} branchName={session.branchName} {conflicts} {busy} />
    {#if layout === "switch" && !conflicted && !nav.comparing}
      <div class="switchbar" role="tablist" aria-label="Pane" transition:slide={{ duration: slideMs(), easing: foldEase }}>
        <button role="tab" class="ghost" class:on={nav.shownPane === "history"} aria-selected={nav.shownPane === "history"} onclick={() => (nav.shownPane = "history")}>History</button>
        <button role="tab" class="ghost" class:on={nav.shownPane === "inspector"} aria-selected={nav.shownPane === "inspector"} onclick={() => (nav.shownPane = "inspector")}>
          {#if planning}Plan{:else if nav.detail}Details{:else if nav.inspector === "oplog"}Op log{:else}Changes <span class="n">{status.entries.length}</span>{/if}
        </button>
      </div>
    {/if}
    <div
      class="body"
      bind:this={bodyEl}
      class:merging={!!conflicted || !!nav.comparing}
      class:side-open={nav.sideOpen}
      class:tight={layout === "stack" && shortWindow.value}
      data-layout={layout}
      data-shown={nav.shownPane}
      style:--side-w={prefs.panes.sidebarWidth != null ? `${prefs.panes.sidebarWidth}px` : undefined}
      style:--insp-w={prefs.panes.inspectorWidth != null ? `${prefs.panes.inspectorWidth}px` : undefined}
      style:--hist-h={prefs.panes.stackHistoryHeight != null ? `${prefs.panes.stackHistoryHeight}px` : undefined}
    >
      {#if nav.sideOpen}
        <button class="bare scrim" aria-label="Close sidebar" tabindex="-1" onclick={() => (nav.sideOpen = false)} transition:fade={{ duration: slideMs() }}></button>
      {/if}
      <div class="contents" data-pane="sidebar">
        <PaneGuard what="The sidebar" class="side">
          <Sidebar
            repoId={opened.id}
            {busy}
            refreshingLocks={extras.refreshingLocks}
            data={extras.branchData}
            stashList={extras.stashList}
            error={extras.branchError}
            stashError={extras.stashError}
            onretry={() => extras.refsRetries++}
            stopped={conflicted ? session.stopped : null}
            selectedStash={nav.detail?.kind === "stash" ? nav.detail.index : null}
            proposals={extras.activeProposals}
            unreadable={extras.unreadableProposals}
            worktrees={extras.linkedWorktrees}
            stacks={extras.stackList}
            selectedProposal={nav.detail?.kind === "proposal" ? nav.detail.id : null}
            workingOpen={nav.inspector === "working" && !nav.detail && !planning && !edits.done}
            changesCount={status.entries.length}
            oplogOpen={nav.inspector === "oplog" && !nav.detail}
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
          {#if conflictPane.current}
            {@const ConflictPane = conflictPane.current}
            <ConflictPane repoId={opened.id} merge={conflicted} {revision} {merging} {rebasing} {sequencer} {conflicts} {extras} {busy} suspended={tabSuspended} />
          {:else if conflictPane.error}
            <p class="note" role="alert">{conflictPane.error.message}</p>
          {/if}
        </PaneGuard>
      {:else if nav.comparing}
        {@const { a, b, file, key } = nav.comparing}
        {#key key}
          <PaneGuard what="The comparison">
            {#if comparePane.current}
              {@const Compare = comparePane.current}
              <Compare
                repoId={opened.id}
                {revision}
                {a}
                {b}
                {file}
                currentBranch={extras.currentBranch?.name ?? null}
                refs={{ branches: extras.branchData, tags: extras.tagList, stashes: extras.stashList, error: extras.branchError ?? extras.stashError }}
                root={opened.root}
                onlaunchfail={session.reportError}
                {busy}
                suspended={tabSuspended}
                ontake={actions.takeFromCompare}
                onclose={() => {
                  nav.comparing = null;
                  void tick().then(() => graph?.focus());
                }}
              />
            {:else if comparePane.error}
              <p class="note" role="alert">{comparePane.error.message}</p>
            {/if}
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
              onfind={() => commands.run("find")}
              onreveal={(row) => graph?.reveal(row)}
              onclosefind={() => {
                finding = false;
                graph?.focus();
              }}
              onerror={session.reportError}
            />
            {#key opened.id}
              {@const id = opened.id}
              <Graph
                bind:this={graph}
                repoId={id}
                rowCount={edits.preview?.rows ?? opened.rows}
                rows={edits.preview ? (start, count) => previewRows(id, start, count) : undefined}
                rowsVersion={`${opened.graphVersion}:${edits.preview?.version ?? 0}`}
                bind:selected={nav.selectedRow}
                onselect={nav.selectRow}
                oncopy={actions.copyHash}
                hits={finding ? findHits : null}
                fadedIds={extras.staleOriginIds}
                onedit={planning ? undefined : (row, edit) => edits.edit(row, edit)}
                onmenu={planning ? undefined : (row, x, y) => { nav.rowMenu = { row, x, y }; }}
                onrefs={planning ? undefined : menus.openRefs}
                oncompare={planning ? undefined : (ra, rb) => nav.openCompare(nav.rowPoint(ra), nav.rowPoint(rb))}
                renaming={edits.renaming}
                onrename={(subject) => edits.rename(subject)}
                onopen={layout === "switch" ? () => (nav.shownPane = "inspector") : undefined}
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
      {#if !conflicted && !nav.comparing}
        <RepoHeadsUp {watch} {follow} midway={!!(planning || merging || rebasing || sequencer)} busy={busy || !!fetching} />
      {/if}
      {#if session.error}
        <div class="errslot">{@render errorBanner()}</div>
      {/if}
    </div>
    {#if nav.rowMenu}
      <ContextMenu
        x={nav.rowMenu.x}
        y={nav.rowMenu.y}
        {...menus.rowMenuContent(nav.rowMenu.row, nav.rowMenu.x, nav.rowMenu.y)}
        onclose={() => {
          nav.rowMenu = null;
        }}
      />
    {/if}
    {#if nav.checkoutMenu}
      <ContextMenu
        {...nav.checkoutMenu}
        onclose={() => {
          nav.checkoutMenu = null;
        }}
      />
    {/if}
    <!-- A hidden tab's dialog waits for its tab: it would hold the app's keys unseen. -->
    {#if active}
      <PaneGuard what="This dialog" onclose={() => (nav.ask = null)}>
        <RepoDialogs
          bind:ask={nav.ask}
          repoId={opened.id}
          repoName={repoName(opened.root)}
          branchName={session.branchName}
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
    upstreamLine={extras.upstreamLine}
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
