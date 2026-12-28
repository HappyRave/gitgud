<script lang="ts">
  import { tick } from "svelte";
  import type { Head, Side } from "$lib/api";
  import { changesHeight, clampList, commitHeight, moveStagedLine, SPLIT_PX, stagedHeight } from "$lib/changes/inspector";
  import { inTextField, isFindKey, workingKey } from "$lib/keys";
  import { prefs, setChangesView, setPaneSize } from "$lib/prefs.svelte";
  import { chipCounts, paneLists, visibleFiles, type PaneKind, type PaneOptions } from "$lib/changes/rows";
  import { changesFilterFor } from "$lib/changes/state.svelte";
  import { laneNotices, stagedReversions } from "$lib/changes/notices";
  import { WorkingSelection } from "$lib/changes/selection.svelte";
  import { leftStash, rowVersion, stageable } from "$lib/changes/working";
  import { repoTab } from "$lib/repo/context";
  import { EMPTY_STATUS } from "$lib/repo/session.svelte";
  import { windowSize } from "$lib/windowSize.svelte";
  import ChangesBar from "./ChangesBar.svelte";
  import CleanPanel from "./CleanPanel.svelte";
  import CommitBox from "./CommitBox.svelte";
  import FileCompare from "$lib/components/compare/FileCompare.svelte";
  import Splitter from "$lib/components/chrome/Splitter.svelte";
  import StatusLane from "./StatusLane.svelte";
  import StatusList from "./StatusList.svelte";
  import Icon from "$lib/components/chrome/Icon.svelte";
  import WorkingFileDiff from "./WorkingFileDiff.svelte";

  const { session, nav, actions, commands, extras, watch } = repoTab();

  let {
    foldDiff = false,
    suspended = false,
  }: {
    /** A short or stacked window (R14): the diff opens over the lists on a file click instead of under them. */
    foldDiff?: boolean;
    /** A dialog is open over the page: the single-key shortcuts stay off. */
    suspended?: boolean;
  } = $props();

  const repoId = $derived(session.id ?? 0);
  const status = $derived(session.status ?? EMPTY_STATUS);
  const revision = $derived(session.revision);
  const busy = $derived(session.busy);
  const selected = $derived(nav.selectedFile);

  const filter = $derived(changesFilterFor(status.root));
  const view = $derived(prefs.changesView);
  const ticks = $derived(view === "ticks");
  const paneOptions: PaneOptions = $derived({
    view,
    query: filter.query,
    exts: filter.exts,
    stats: extras.stats,
    folds: filter.folds,
    foldMeta: true,
  });
  /** Each pane's lists, as drawn. */
  const panes = $derived.by(() => {
    const listsOf = (pane: PaneKind) => paneLists(status, pane, paneOptions);
    return ticks
      ? { all: listsOf("all"), staged: [], changes: [] }
      : { all: [], staged: listsOf("staged"), changes: listsOf("changes") };
  });
  const lists = $derived([...panes.all, ...panes.staged, ...panes.changes]);
  /** The files the arrow keys walk: filtered, folded folders skipped. */
  const order = $derived(visibleFiles(lists));
  const chips = $derived(chipCounts(status, true));
  let bar = $state<ReturnType<typeof ChangesBar> | null>(null);

  /** Ctrl+F with focus in the working copy filters its files; elsewhere it finds in the history. */
  function filterKey(el: HTMLElement) {
    const onkey = (e: KeyboardEvent) => {
      if (bar && isFindKey(e)) {
        e.preventDefault();
        e.stopPropagation();
        bar.focus();
      }
    };
    el.addEventListener("keydown", onkey);
    return () => el.removeEventListener("keydown", onkey);
  }

  let pane = $state<HTMLElement | null>(null);
  /** Everything but the pane being resized: header, view / filter bar, the other list, splitters, the smallest diff, lane and commit box. */
  const fixedRest = (other: number) => 28 + BAR_PX + other + 2 * SPLIT_PX + 140 + 26 + commitHeight();
  const BAR_PX = 55;

  function resizeChanges(h: number) {
    setPaneSize("workingChangesHeight", clampList(h, pane?.clientHeight || 800, fixedRest(stagedHeight())));
  }

  function moveStaged(start: { staged: number; changes: number }, d: number) {
    const { staged, changes } = moveStagedLine(start, d, (pane?.clientHeight || 800) - fixedRest(0));
    setPaneSize("workingStagedHeight", staged);
    setPaneSize("workingChangesHeight", changes);
  }

  const currentLists = () => ({ staged: stagedHeight(), changes: changesHeight() });

  function headText(head: Head) {
    switch (head.kind) {
      case "branch":
        return head.name;
      case "unborn":
        return `${head.name} (no commits yet)`;
      case "detached":
        return `detached at ${head.id}`;
    }
  }
  let diffView = $state<ReturnType<typeof WorkingFileDiff> | null>(null);
  let commitBox = $state<ReturnType<typeof CommitBox> | null>(null);

  /** With `foldDiff`: the diff is open over the lists. */
  let diffOpen = $state(false);
  /** Read mode: the diff has the lists' room, the lane and commit box staying. */
  let reading = $state(false);
  /** Ultrawide: the diff has a column of its own beside the lists. */
  const beside = $derived(windowSize.width >= 2400);
  const overLists = $derived(!!selected && (foldDiff ? diffOpen : reading && !beside));

  function backToFiles() {
    diffOpen = false;
    reading = false;
  }

  const selection = new WorkingSelection({
    get order() {
      return order;
    },
    get onePane() {
      return ticks;
    },
    get active() {
      return nav.selectedFile;
    },
    set active(file) {
      nav.selectedFile = file;
    },
  });

  /** Right-click › Compare: the picked files side by side in the diff's place. */
  function compareFiles(paths: string[], side: Side) {
    selection.comparing = paths.map((path) => ({ path, at: rowVersion(status.entries, path, side) }));
    diffOpen = true;
  }

  // A focused row that leaves its list drops the focus on the page, and the pane's keys with it.
  $effect.pre(() => {
    void status;
    if (!pane?.contains(document.activeElement)) {
      return;
    }
    tick().then(() => {
      if (document.activeElement === document.body) {
        (pane?.querySelector<HTMLElement>("[data-file-row].current") ?? pane)?.focus({ preventScroll: true });
      }
    });
  });

  const clean = $derived(status.entries.length === 0);
  const staged = $derived(new Set(status.entries.filter((e) => e.index).map((e) => e.path)));

  /** Whether the selected file's hunks can be staged one at a time. */
  const perHunk = $derived.by(() => {
    const entry = status.entries.find((e) => e.path === selected?.path);
    if (!entry || entry.kind !== "tracked") {
      return false;
    }
    return selected?.side === "staged" ? entry.index === "modified" : entry.worktree === "modified";
  });

  /** Moves keyboard focus here (Ctrl+1), so the working-copy keys apply. */
  export function focus() {
    pane?.focus();
  }

  /** Focuses the commit message ("Commit, then pull"). */
  export function focusCommit() {
    commitBox?.focus();
  }

  /** Overlaps git may not merge by itself. */
  const risky = $derived((session.midway ? [] : (watch.radar?.files ?? [])).filter((f) => f.risk !== "merges"));

  const lockable = $derived.by(() => {
    const path = selected?.side === "unstaged" && extras.locksSupported ? selected.path : null;
    const free = status.entries.some((e) => e.lfs && e.path === path) && !extras.locks.some((l) => l.path === path);
    return free ? path : null;
  });

  const notices = $derived(
    laneNotices(
      {
        reversions: stagedReversions(extras.reversions, staged),
        risky,
        pullAfterCommit: actions.pullAfterCommit,
        lockable,
        metaIssues: extras.metaIssues,
        left: status.head.kind === "branch" ? leftStash(extras.stashList, status.head.name) : null,
        busy,
      },
      {
        showReversions: showFiles,
        lock: actions.lockFile,
        // The riskiest first.
        showOverlap: () => showFiles(risky.map((f) => f.path), risky[0].newestCommit),
        showStash: nav.selectStashFromDrawer,
        popStash: actions.stashPop,
      },
    ),
  );

  /** Selects those of `paths` in the lists; with none of them there, shows `commit`, which changed them. */
  function showFiles(paths: string[], commit: string) {
    if (selection.pick(paths)) {
      backToFiles();
    } else {
      nav.revealInGraph(commit);
    }
  }

  /** Only with nothing focused or focus in this pane: the graph and sidebar have their own keys. */
  const keysElsewhere = (target: EventTarget | null) =>
    suspended || (target instanceof Node && target !== document.body && !pane?.contains(target));

  /** Takes Esc before the tab's own Esc (registered first), which would leave this pane too. */
  function onEscape(event: KeyboardEvent) {
    if (event.key !== "Escape" || keysElsewhere(event.target) || inTextField(event.target) || !(overLists || selection.keys.size > 1)) {
      return;
    }
    event.preventDefault();
    event.stopPropagation();
    if (overLists) {
      backToFiles();
    } else {
      selection.only(selected);
    }
  }

  function onKeydown(event: KeyboardEvent) {
    const target = event.target;
    if (keysElsewhere(target)) {
      return;
    }
    const action = workingKey(event);
    if (!action || (action === "toggle" && target instanceof HTMLButtonElement && !target.hasAttribute("data-file-row"))) {
      return;
    }
    const file = selected;
    let handled = true;
    switch (action) {
      case "down":
      case "up":
        selection.step(action === "down" ? 1 : -1);
        break;
      case "extendDown":
      case "extendUp":
        selection.extend(action === "extendDown" ? 1 : -1);
        break;
      // Stage and unstage queue behind a running write, each file showing it's on its way.
      case "toggle":
        if (file) {
          const paths = selection.paths(file);
          selection.leaving(file, paths);
          (file.side === "staged" ? actions.unstage : actions.stage)(paths);
        }
        break;
      case "discardFile":
        if (file?.side === "unstaged" && !busy) {
          actions.discard(selection.paths(file));
        }
        break;
      case "stageAll": {
        const paths = stageable(
          status.entries,
          lists.filter((l) => l.title === "Changes" || l.title === "Untracked").flatMap((l) => l.paths),
          actions.pending,
        );
        if (paths.length) {
          actions.stage(paths);
        }
        break;
      }
      case "message":
        commitBox?.focus();
        break;
      default:
        handled =
          diffView?.hunkKey(
            ({ nextHunk: "next", prevHunk: "prev", stageHunk: "stage", unstageHunk: "unstage", discardHunk: "discard" } as const)[
              action
            ],
          ) ?? false;
    }
    if (handled) {
      event.preventDefault();
    }
  }
</script>

<svelte:window onkeydown={onKeydown} onkeydowncapture={onEscape} />

<div
  class="wc"
  class:fold={foldDiff}
  class:open={foldDiff && overLists}
  class:reading={!foldDiff && overLists}
  class:ticks
  bind:this={pane}
  tabindex="-1"
  role="group"
  aria-label="Working copy pane"
  {@attach filterKey}
>
  <div class="ph" title={status.root}>
    Working copy <span class="ct">· <span data-testid="head" class:detached={status.head.kind === "detached"}>{headText(status.head)}</span></span>
    <span class="r">Ctrl+1</span>
  </div>
  {#snippet list(which: PaneKind)}
    <StatusList
      pane={which}
      lists={panes[which]}
      query={filter.query}
      exts={filter.exts}
      onfold={(key, open) => filter.setFold(key, open)}
      onclearfilter={() => filter.clear()}
      {selected}
      selectedKeys={selection.keys}
      {order}
      onselectfile={(path, side, mods) => {
        selection.click({ path, side }, mods);
        diffOpen = !mods?.ctrl && !mods?.shift;
        reading = false;
      }}
      onopenfile={() => (reading = true)}
      onselectfolder={(paths, side, openKeys, mods) => {
        filter.openFolds(openKeys);
        const inside = new Set(paths);
        selection.clickFolder(order.filter((f) => inside.has(f.path) && (!side || f.side === side)), mods);
        diffOpen = false;
      }}
      onclearselection={() => selection.only(null)}
      oncompare={compareFiles}
    />
  {/snippet}
  {#if session.reading}
    <div class="unread">
      {#if session.unread}
        <b>The changes couldn't be read</b>
        <button type="button" onclick={session.readFiles}>Try again</button>
      {:else}
        <span class="ab late">Reading changes…</span>
      {/if}
    </div>
  {:else if clean}
    <CleanPanel
      head={status.head}
      current={extras.currentBranch}
      hasRemote={extras.hasRemote}
      canPush={commands.can.push}
      canPull={commands.can.pull}
      lastAction={session.lastAction}
      undoable={!session.undoDrift}
      onpush={commands.runPush}
      onpull={commands.runPull}
      onamend={() => commitBox?.amendLast()}
    />
  {:else}
    <ChangesBar
      bind:this={bar}
      {filter}
      {view}
      {chips}
      onview={(v) => {
        setChangesView(v);
        selection.only(selected);
      }}
    />
    {#if ticks}
      <div class="slot changes" style:--h="{stagedHeight() + SPLIT_PX + changesHeight()}px">{@render list("all")}</div>
    {:else}
      <div class="slot staged" style:--h="{stagedHeight()}px">{@render list("staged")}</div>
      <Splitter
        orientation="horizontal"
        label="Resize staged list"
        class="wc-split1"
        measure={currentLists}
        onmove={moveStaged}
        onreset={() => setPaneSize("workingStagedHeight", null)}
      />
      <div class="slot changes" style:--h="{changesHeight()}px">{@render list("changes")}</div>
    {/if}
    <Splitter
      orientation="horizontal"
      label="Resize changes list"
      class="wc-split2"
      measure={changesHeight}
      onmove={(from, d) => resizeChanges(from + d)}
      onreset={() => setPaneSize("workingChangesHeight", null)}
    />
    <div class="diffbox">
      {#if selection.comparing}
        <FileCompare
          {repoId}
          files={selection.comparing}
          bust={revision}
          onclose={() => {
            selection.comparing = null;
            backToFiles();
          }}
        />
      {:else if selected}
        {@const file = selected}
        <WorkingFileDiff
          bind:this={diffView}
          {repoId}
          path={file.path}
          side={file.side}
          {revision}
          {perHunk}
          {busy}
          onhunk={(action, hunk) => actions.hunk(file.path, action, hunk)}
          onlines={(action, select) => actions.lines(file.path, action, select)}
          onhistory={nav.openFileHistory}
          onblame={nav.openFileBlame}
          onback={overLists ? backToFiles : undefined}
          onexpand={foldDiff || overLists || beside ? undefined : () => (reading = true)}
        />
      {:else}
        <div class="no-file">
          <span class="dh-empty">No file selected</span>
          <p class="ab">Pick a file to see its diff.</p>
        </div>
      {/if}
    </div>
  {/if}
  <StatusLane {notices}>
    {#if !clean}
      <span class="keys"
        ><Icon name="kUpDown" /> files · Space stage / unstage · A stage all · Shift+<Icon name="kBackspace" /> discard · C message</span
      >
      <button class="stashbtn xxs" disabled={busy} onclick={nav.openStash}>Stash…</button>
    {/if}
  </StatusLane>
  <CommitBox
    bind:this={commitBox}
    {repoId}
    root={status.root}
    staged={staged.size}
    branch={session.branchName}
    {busy}
    proposed={session.proposed}
    oncommit={actions.commit}
    ondraft={actions.draftCommitMessage}
  />
</div>

<style>
  .wc {
    display: flex;
    flex-direction: column;
    flex: 1;
    min-height: 0;
  }
  .wc:focus {
    outline: none;
  }
  .wc:focus-visible > .ph {
    box-shadow: inset 0 -2px 0 var(--l0);
  }
  .ph {
    flex: none;
  }
  .detached {
    color: var(--bad-ink);
    font-weight: 600;
  }
  /* Heights come from the splitters, never from the rows: staging or a new file moves nothing. */
  .slot {
    flex: 0 1 var(--h);
    min-height: 60px;
    overflow: hidden;
  }
  .unread {
    flex: 1;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 8px;
  }
  .diffbox {
    flex: 1 1 0;
    min-height: 120px;
    display: flex;
    flex-direction: column;
  }
  .no-file {
    flex: 1;
    display: flex;
    flex-direction: column;
  }
  .dh-empty {
    display: flex;
    align-items: center;
    height: 28px;
    padding: 0 10px;
    border-bottom: 1px solid var(--line);
    color: var(--muted);
    font-size: 11.5px;
  }
  .no-file p {
    margin: auto;
  }
  .keys {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .diffbox > :global(section) {
    flex: 1;
  }
  .diffbox > :global(.working-diff) {
    border-top: 0;
  }
  .diffbox :global(.diff) {
    flex: 1;
  }
  .reading > .slot,
  .reading > :global(.cbar),
  .reading > :global(.wc-split1),
  .reading > :global(.wc-split2) {
    display: none;
  }
  /* R14: a short or stacked window; the lists keep the room, a file click opens its diff over them. */
  .fold > :global(.wc-split2),
  .fold:not(.open) > .diffbox {
    display: none;
  }
  .fold > .changes {
    flex: 1 1 0;
  }
  .fold.open > .slot,
  .fold.open > :global(.cbar),
  .fold.open > :global(.wc-split1),
  .fold.open > :global(.lane),
  .fold.open > :global(form) {
    display: none;
  }
  .fold.open > .diffbox {
    min-height: 0;
  }
  .stashbtn {
    flex: none;
  }
  /* Ultrawide (R1, decided): lists, lane and commit box | diff. */
  @media (min-width: 2400px) {
    .wc {
      display: grid;
      grid-template-columns: minmax(320px, 2fr) 3fr;
      grid-template-rows: auto auto auto auto minmax(0, 1fr) auto auto;
      grid-template-areas:
        "ph ph"
        "bar diff"
        "staged diff"
        "split diff"
        "changes diff"
        "lane diff"
        "commit diff";
    }
    .ph {
      grid-area: ph;
    }
    .wc > :global(.cbar) {
      grid-area: bar;
    }
    .staged {
      grid-area: staged;
      height: var(--h);
    }
    .wc > :global(.wc-split1) {
      grid-area: split;
    }
    .changes {
      grid-area: changes;
      min-height: 0;
    }
    .wc > :global(.wc-split2) {
      display: none;
    }
    .diffbox {
      grid-area: diff;
      border-left: 1px solid var(--line);
    }
    .wc > :global(.clean) {
      grid-area: 2 / 1 / lane / -1;
    }
    .wc > :global(.lane) {
      grid-area: lane;
    }
    .wc > :global(form) {
      grid-area: commit;
      max-height: none;
    }
  }
</style>
