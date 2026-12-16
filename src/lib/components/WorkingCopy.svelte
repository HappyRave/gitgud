<script lang="ts">
  import { tick } from "svelte";
  import type { Branch, CommitOptions, Head, Hunk, LfsLock, LineSelect, MetaIssue, Overlap, OverlapFile, Side, StashEntry, Status } from "$lib/api";
  import { changesHeight, clampList, commitHeight, moveStagedLine, SPLIT_PX, stagedHeight } from "$lib/inspector";
  import { inTextField, isFindKey, workingKey } from "$lib/keys";
  import { prefs, setChangesView, setPaneSize } from "$lib/prefs.svelte";
  import { chipCounts, NO_STATS, paneLists, visibleFiles, type ChangeStatsBySide, type PaneKind, type PaneOptions } from "$lib/changes/rows";
  import { changesFilterFor } from "$lib/changes/state.svelte";
  import { laneLine } from "$lib/overlap/radar";
  import { leftStash } from "$lib/refs/leftStash";
  import type { Pending } from "$lib/repo/actions.svelte";
  import { getRepoTab } from "$lib/repo/context";
  import { fileName } from "$lib/text";
  import { windowSize } from "$lib/windowSize.svelte";
  import {
    applyFileClick,
    applyFolderClick,
    extendFileSelection,
    fileAfter,
    fileKey,
    selectedPathsForSide,
    singleFileSelection,
    stageable,
    stepFile,
    type FileRef,
    type FileSelection,
  } from "$lib/working";
  import type { PickedFile } from "$lib/compare/files";
  import type { ImageAt } from "$lib/images";
  import ChangesBar from "./ChangesBar.svelte";
  import CleanPanel from "./CleanPanel.svelte";
  import CommitBox from "./CommitBox.svelte";
  import FileCompare from "./FileCompare.svelte";
  import Splitter from "./Splitter.svelte";
  import StatusLane, { type LaneNotice } from "./StatusLane.svelte";
  import StatusList, { type FileActions } from "./StatusList.svelte";
  import Icon from "./Icon.svelte";
  import WorkingFileDiff from "./WorkingFileDiff.svelte";

  const { session, nav, actions, commands } = getRepoTab();

  let {
    repoId,
    status,
    revision,
    branch,
    busy = false,
    suspended = false,
    lastAction = null,
    metaIssues = [],
    locks = [],
    locksSupported = false,
    overlap = null,
    pullAfterCommit = false,
    currentBranch = null,
    hasRemote = false,
    onseechange = nav && ((file) => nav.revealInGraph(file.newestCommit)),
    onlaunchfail = session?.reportError,
    selected = $bindable(null),
    onstage = actions?.stage ?? (() => {}),
    onunstage = actions?.unstage ?? (() => {}),
    pending = actions?.pending ?? new Map(),
    landed = actions?.landed ?? new Set(),
    ondiscard = actions?.discard ?? (() => {}),
    onhunk = actions?.hunk ?? (() => {}),
    onlines = actions?.lines,
    onhistory = nav?.openFileHistory,
    onblame = nav?.openFileBlame,
    onlock = actions?.lockFile,
    onunlock = actions?.unlockFile,
    oncommit = actions?.commit ?? (async () => {}),
    ondraft = actions?.draftCommitMessage,
    onstash = nav?.openStash,
    stashes = [],
    onstashselect = nav?.selectStashFromDrawer,
    onstashpop = actions?.stashPop,
    fileActions = {
      history: onhistory,
      blame: onblame,
      compareHead: nav?.compareWithHead,
      stash: nav?.openStashFiles,
      ignore: nav?.openIgnore,
    },
    foldDiff = false,
    stats = NO_STATS,
  }: {
    /** Lines added / removed per changed file (R20 W2). */
    stats?: ChangeStatsBySide;
    /** A short or stacked window (R14): the diff opens over the lists on a file click instead of under them. */
    foldDiff?: boolean;
    repoId: number;
    status: Status;
    revision: number;
    branch: string;
    busy?: boolean;
    /** A dialog is open over the page: the single-key shortcuts stay off. */
    suspended?: boolean;
    lastAction?: string | null;
    metaIssues?: MetaIssue[];
    locks?: LfsLock[];
    locksSupported?: boolean;
    /** Files also changed on the upstream (R11 overlap radar). */
    overlap?: Overlap | null;
    /** "Commit, then pull" is armed: the next commit pulls. */
    pullAfterCommit?: boolean;
    /** For the clean panel: what's left to push or pull. */
    currentBranch?: Branch | null;
    hasRemote?: boolean;
    stashes?: StashEntry[];
    onstashselect?: (index: number) => void;
    onstashpop?: (index: number) => unknown;
    /** Shows the remote commit that changed a file. */
    onseechange?: (file: OverlapFile) => void;
    /** A file menu's Explorer / terminal / editor action failed. */
    onlaunchfail?: (err: unknown) => void;
    /** The file whose diff is shown. */
    selected?: FileRef | null;
    onstage?: (paths: string[]) => void;
    onunstage?: (paths: string[]) => void;
    /** Files with a stage / unstage on its way, and whether each ends up staged. */
    pending?: ReadonlyMap<string, Pending>;
    /** Files whose stage / unstage just landed. */
    landed?: ReadonlySet<string>;
    ondiscard?: (paths: string[]) => void;
    onhunk?: (path: string, action: "stage" | "unstage" | "discard", hunk: Hunk) => void;
    onlines?: (path: string, action: "stage" | "unstage" | "discard", select: LineSelect) => void;
    onhistory?: (path: string) => void;
    onblame?: (path: string) => void;
    onlock?: (path: string) => void;
    onunlock?: (path: string, force: boolean) => void;
    oncommit?: (message: string, options?: CommitOptions) => Promise<void>;
    ondraft?: () => Promise<string | null>;
    onstash?: () => void;
    fileActions?: FileActions;
  } = $props();

  const filter = $derived(changesFilterFor(status.root));
  const view = $derived(prefs.changesView);
  const ticks = $derived(view === "ticks");
  const paneOptions: PaneOptions = $derived({
    view,
    query: filter.query,
    exts: filter.exts,
    stats,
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
  let dragStart = 0;
  let lineStart = { staged: 0, changes: 0 };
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

  let anchor = $state<FileRef | null>(null);
  let multiSide = $state<Side | null>(null);
  let multiKeys = $state<Set<string>>(new Set());

  const selectedKeys = $derived.by(() => {
    const valid = new Set(order.map((f) => fileKey(f.path, f.side)));
    if (!selected || !valid.has(fileKey(selected.path, selected.side))) {
      return new Set<string>();
    }
    const out = new Set<string>();
    if (multiSide === selected.side) {
      for (const k of multiKeys) {
        if (valid.has(k)) {
          out.add(k);
        }
      }
    }
    out.add(fileKey(selected.path, selected.side));
    return out;
  });

  /** After Space: the file an arrow key goes to once the staged one has left its list. */
  let resume: FileRef | null = null;

  function applySelection(next: FileSelection) {
    resume = null;
    selected = next.active;
    anchor = next.anchor;
    multiSide = next.active?.side ?? null;
    multiKeys = next.keys;
    if (next.keys.size < 2) {
      comparing = null;
    }
  }

  /** Files shown side by side in the diff's place (right-click › Compare), until the selection is one file again. */
  let comparing = $state.raw<PickedFile[] | null>(null);

  /** The version a row shows: staged files from the index, the rest from disk; a deleted file from before it went. */
  function rowVersion(path: string, side: Side): ImageAt {
    const entry = status.entries.find((e) => e.path === path);
    if (side === "staged") {
      return { at: entry?.index === "deleted" ? "head" : "index" };
    }
    return { at: entry?.worktree === "deleted" ? "index" : "worktree" };
  }

  function compareFiles(paths: string[], side: Side) {
    comparing = paths.map((path) => ({ path, at: rowVersion(path, side) }));
    diffOpen = true;
  }

  function currentSelection(): FileSelection {
    return { active: selected, anchor, keys: new Set(selectedKeys) };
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
  const stagedCount = $derived(status.entries.filter((e) => e.index).length);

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
  const risky = $derived((overlap?.files ?? []).filter((f) => f.risk !== "merges"));

  const suggestLock = $derived(
    !!selected &&
      locksSupported &&
      selected.side === "unstaged" &&
      !!onlock &&
      status.entries.some((e) => e.lfs && e.path === selected?.path) &&
      !locks.some((l) => l.path === selected?.path),
  );

  const left = $derived(status.head.kind === "branch" ? leftStash(stashes, status.head.name) : null);

  /** Everything that used to push the panes around, most urgent first; the lane shows the first. */
  const notices = $derived.by(() => {
    const out: LaneNotice[] = [];
    const pulled = risky.filter((f) => !f.trunk);
    if (pullAfterCommit && pulled.length) {
      out.push({
        id: "pull",
        strong: "Pulls after this commit",
        text: `to merge ${pulled.length === 1 ? fileName(pulled[0].path) : `${pulled.length} files`} with ${pulled[0].on}.`,
      });
    }
    if (suggestLock && selected && onlock) {
      const path = selected.path;
      out.push({
        id: "lock",
        text: "This LFS asset isn't locked yet.",
        actions: [{ label: "Lock file", run: () => onlock(path), disabled: busy }],
      });
    }
    for (const issue of metaIssues) {
      out.push({ id: `meta:${issue.kind}:${issue.path}`, strong: ".meta", text: issue.detail });
    }
    if (risky.length && !pullAfterCommit) {
      out.push({ id: "overlap", label: "Also changed on the remote", text: laneLine(risky), quiet: true, actions: [{ label: "Show", run: showOverlap }] });
    }
    if (left) {
      const { index } = left;
      out.push({
        id: "left",
        text: `Stashed here before switching to ${left.to}`,
        quiet: true,
        icon: "stash",
        actions: [
          { label: "Show", run: () => onstashselect?.(index) },
          { label: "Pop", run: () => onstashpop?.(index), disabled: busy },
        ],
      });
    }
    return out;
  });

  /** Selects the files that also changed on the remote, the riskiest first; with none of them in the list, shows the remote's change. */
  function showOverlap() {
    const paths = risky.map((f) => f.path);
    const files = order.filter((f) => paths.includes(f.path)).sort((a, b) => paths.indexOf(a.path) - paths.indexOf(b.path));
    const first = files[0];
    if (!first) {
      onseechange?.(risky[0]);
      return;
    }
    backToFiles();
    const keys = new Set(files.filter((f) => f.side === first.side).map((f) => fileKey(f.path, f.side)));
    applySelection({ active: first, anchor: first, keys });
  }

  /** Only with nothing focused or focus in this pane: the graph and sidebar have their own keys. */
  const keysElsewhere = (target: EventTarget | null) =>
    suspended || (target instanceof Node && target !== document.body && !pane?.contains(target));

  /** Takes Esc before the tab's own Esc (registered first), which would leave this pane too. */
  function onEscape(event: KeyboardEvent) {
    if (event.key !== "Escape" || keysElsewhere(event.target) || inTextField(event.target) || !(overLists || selectedKeys.size > 1)) {
      return;
    }
    event.preventDefault();
    event.stopPropagation();
    if (overLists) {
      backToFiles();
    } else {
      applySelection(singleFileSelection(selected));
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
      case "up": {
        const back = file || !resume ? undefined : order.find((f) => f.path === resume?.path && (ticks || f.side === resume.side));
        applySelection(singleFileSelection(back ?? stepFile(order, file, action === "down" ? 1 : -1)));
        break;
      }
      case "extendDown":
      case "extendUp":
        applySelection(extendFileSelection(order, currentSelection(), action === "extendDown" ? 1 : -1));
        break;
      // Stage and unstage queue behind a running write, each file showing it's on its way.
      case "toggle":
        if (file) {
          const picked = selectedPathsForSide(order, selectedKeys, file.side);
          const paths = picked.length ? picked : [file.path];
          resume = fileAfter(order, file, paths, ticks);
          (file.side === "staged" ? onunstage : onstage)(paths);
        }
        break;
      case "discardFile":
        if (file?.side === "unstaged" && !busy) {
          const paths = selectedPathsForSide(order, selectedKeys, "unstaged");
          ondiscard(paths.length ? paths : [file.path]);
        }
        break;
      case "stageAll": {
        const paths = stageable(
          status.entries,
          lists.filter((l) => l.title === "Changes" || l.title === "Untracked").flatMap((l) => l.paths),
          pending,
        );
        if (paths.length) {
          onstage(paths);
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
      {status}
      pane={which}
      lists={panes[which]}
      query={filter.query}
      exts={filter.exts}
      {stats}
      onfold={(key, open) => filter.setFold(key, open)}
      onclearfilter={() => filter.clear()}
      {busy}
      {selected}
      {selectedKeys}
      {locks}
      {order}
      {locksSupported}
      {overlap}
      {onlaunchfail}
      {onstage}
      {onunstage}
      {pending}
      {landed}
      onselectfile={(path, side, mods) => {
        applySelection(applyFileClick(order, currentSelection(), { path, side }, mods));
        diffOpen = !mods?.ctrl && !mods?.shift;
        reading = false;
      }}
      onopenfile={() => (reading = true)}
      onselectfolder={(paths, side, openKeys, mods) => {
        filter.openFolds(openKeys);
        const inside = new Set(paths);
        const files = order.filter((f) => inside.has(f.path) && (!side || f.side === side));
        applySelection(applyFolderClick(order, currentSelection(), files, mods));
        diffOpen = false;
      }}
      onclearselection={() => applySelection(singleFileSelection(null))}
      {ondiscard}
      {onlock}
      {onunlock}
      oncompare={compareFiles}
      {fileActions}
    />
  {/snippet}
  {#if clean}
    <CleanPanel
      head={status.head}
      current={currentBranch}
      {hasRemote}
      canPush={commands?.can.push}
      canPull={commands?.can.pull}
      {lastAction}
      onpush={commands?.runPush}
      onpull={commands?.runPull}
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
        applySelection(singleFileSelection(selected));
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
        onstart={() => (lineStart = currentLists())}
        ondrag={(d) => moveStaged(lineStart, d)}
        onstep={(d) => moveStaged(currentLists(), d)}
        onreset={() => setPaneSize("workingStagedHeight", null)}
      />
      <div class="slot changes" style:--h="{changesHeight()}px">{@render list("changes")}</div>
    {/if}
    <Splitter
      orientation="horizontal"
      label="Resize changes list"
      class="wc-split2"
      onstart={() => (dragStart = changesHeight())}
      ondrag={(d) => resizeChanges(dragStart + d)}
      onstep={(d) => resizeChanges(changesHeight() + d)}
      onreset={() => setPaneSize("workingChangesHeight", null)}
    />
    <div class="diffbox">
      {#if comparing}
        <FileCompare
          {repoId}
          files={comparing}
          bust={revision}
          onclose={() => {
            comparing = null;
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
          onhunk={(action, hunk) => onhunk(file.path, action, hunk)}
          onlines={onlines ? (action, select) => onlines(file.path, action, select) : undefined}
          {onhistory}
          {onblame}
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
      {#if onstash}
        <button class="stashbtn xxs" disabled={busy} onclick={onstash}>Stash…</button>
      {/if}
    {/if}
  </StatusLane>
  <CommitBox bind:this={commitBox} {repoId} root={status.root} staged={stagedCount} {branch} {busy} {oncommit} {ondraft} />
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
