<script lang="ts" module>
  /** A file menu's entries beyond staging and locks; one left out isn't offered. */
  export interface FileActions {
    history?: (path: string) => void;
    blame?: (path: string) => void;
    compareHead?: (path: string) => void;
    stash?: (paths: string[]) => void;
    /** Untracked files only. */
    ignore?: (path: string) => void;
  }
</script>

<script lang="ts">
  import { onDestroy, tick as settled, untrack } from "svelte";
  import { ArmedConfirm } from "$lib/armedConfirm.svelte";
  import type { Entry, LfsLock, Overlap, Side, Status } from "$lib/api";
  import type { Pending } from "$lib/repo/actions.svelte";
  import { parseFilter, type FilterQuery } from "$lib/changes/filter";
  import {
    CHANGE_LETTER,
    itemPaths,
    NO_STATS,
    sideIn,
    statOf,
    type ChangeStatsBySide,
    type Item,
    type ListTitle,
    type PaneKind,
    type PaneList,
    type Row,
  } from "$lib/changes/rows";
  import { launchItems } from "$lib/launch";
  import { overlapLookup } from "$lib/overlap/radar";
  import { getRepoTab } from "$lib/repo/context";
  import { fileName, plural } from "$lib/text";
  import ContextMenu, { grouped, menuPosition, type MenuItem, type OpenMenu } from "$lib/components/chrome/ContextMenu.svelte";
  import { canCompare } from "$lib/viewers/route";
  import { fileKey, fileOrder, pickedPaths, selectedPathsForSide, stageable } from "$lib/working";
  import ChangeBadge from "$lib/components/chrome/ChangeBadge.svelte";
  import FolderRow from "$lib/components/chrome/FolderRow.svelte";
  import Icon from "$lib/components/chrome/Icon.svelte";
  import LineStat from "$lib/components/chrome/LineStat.svelte";
  import LockIcon from "$lib/components/chrome/LockIcon.svelte";
  import OverlapMark from "$lib/components/repo/OverlapMark.svelte";
  import RowPath from "$lib/components/chrome/RowPath.svelte";
  import RowTag from "$lib/components/chrome/RowTag.svelte";

  const EMPTY_QUERY = parseFilter("");
  const EMPTY_STATUS: Status = { root: "", head: { kind: "unborn", name: "" }, entries: [] };
  const EMPTY_PENDING = new Map<string, Pending>();
  const EMPTY_LANDED = new Set<string>();
  const tab = getRepoTab();

  let {
    status: givenStatus,
    pane = "changes",
    lists,
    query = EMPTY_QUERY,
    exts = new Set(),
    stats: givenStats,
    busy: givenBusy,
    selected = null,
    selectedKeys = null,
    locks: givenLocks,
    order: givenOrder,
    locksSupported: givenLocksSupported,
    overlap: givenOverlap,
    onlaunchfail: givenOnlaunchfail,
    onstage: givenOnstage,
    onunstage: givenOnunstage,
    pending: givenPending,
    landed: givenLanded,
    onselectfile,
    onselectfolder,
    onclearselection,
    ondiscard: givenOndiscard,
    onlock: givenOnlock,
    onunlock: givenOnunlock,
    oncompare,
    onopenfile,
    fileActions: givenFileActions,
    onfold,
    onclearfilter,
  }: {
    status?: Status;
    /** Changes (with untracked files and conflicts), Staged, or the Ticks view's one pane. */
    pane?: PaneKind;
    /** The pane's lists, from `paneLists`. */
    lists: PaneList[];
    /** The filter field, read; `exts` are the picked type chips. */
    query?: FilterQuery;
    exts?: ReadonlySet<string>;
    stats?: ChangeStatsBySide;
    busy?: boolean;
    /** The file whose diff is shown, and on which side. */
    selected?: { path: string; side: Side } | null;
    /** All selected rows (`${side}:${path}`) when multi-selecting. */
    selectedKeys?: ReadonlySet<string> | null;
    locks?: LfsLock[];
    order?: { path: string; side: Side }[];
    locksSupported?: boolean;
    /** Files also changed on the upstream (R11 overlap radar), marked on their rows. */
    overlap?: Overlap | null;
    /** A file menu's Explorer / terminal / editor action failed. */
    onlaunchfail?: (err: unknown) => void;
    onstage?: (paths: string[]) => void;
    onunstage?: (paths: string[]) => void;
    /** Files with a stage / unstage on its way: their boxes show where they're going, their rows that
     *  something runs. Stage and unstage stay live meanwhile; each click queues. */
    pending?: ReadonlyMap<string, Pending>;
    /** Files whose stage / unstage just landed: their boxes settle in. */
    landed?: ReadonlySet<string>;
    onselectfile?: (path: string, side: Side, mods?: { ctrl: boolean; shift: boolean }) => void;
    /** Ctrl / Shift on a folder: its files on `side` (any side in the Ticks pane), after opening `openKeys`' folds. */
    onselectfolder?: (paths: string[], side: Side | null, openKeys: string[], mods: { ctrl: boolean; shift: boolean }) => void;
    onclearselection?: () => void;
    /** Throws away unstaged changes; undoable with Ctrl+Z. */
    ondiscard?: (paths: string[]) => void;
    onlock?: (path: string) => void;
    onunlock?: (path: string, force: boolean) => void;
    /** Opens the selected files side by side, the first picked against the others. */
    oncompare?: (paths: string[], side: Side) => void;
    /** Double-click: the file's diff takes the lists' room. */
    onopenfile?: () => void;
    /** What else a file's menu offers. */
    fileActions?: FileActions;
    onfold?: (key: string, open: boolean) => void;
    /** "Clear filter" on a pane the filter emptied. */
    onclearfilter?: () => void;
  } = $props();

  const status = $derived(givenStatus ?? tab.session?.status ?? EMPTY_STATUS);
  const stats = $derived(givenStats ?? tab.extras?.stats ?? NO_STATS);
  const busy = $derived(givenBusy ?? tab.session?.busy ?? false);
  const locks = $derived(givenLocks ?? tab.extras?.locks ?? []);
  const locksSupported = $derived(givenLocksSupported ?? tab.extras?.locksSupported ?? false);
  const overlap = $derived(
    givenOverlap !== undefined
      ? givenOverlap
      : tab.session?.merging || tab.session?.rebasing || tab.session?.sequencer
        ? null
        : (tab.watch?.radar ?? null),
  );
  const pending = $derived(givenPending ?? tab.actions?.pending ?? EMPTY_PENDING);
  const landed = $derived(givenLanded ?? tab.actions?.landed ?? EMPTY_LANDED);
  const onlaunchfail = $derived(givenOnlaunchfail ?? tab.session?.reportError);
  const onstage = $derived(givenOnstage ?? tab.actions?.stage ?? (() => {}));
  const onunstage = $derived(givenOnunstage ?? tab.actions?.unstage ?? (() => {}));
  const ondiscard = $derived(givenOndiscard ?? tab.actions?.discard);
  const onlock = $derived(givenOnlock ?? tab.actions?.lockFile);
  const onunlock = $derived(givenOnunlock ?? tab.actions?.unlockFile);
  const fileActions = $derived<FileActions>(
    givenFileActions ??
      (tab.nav
        ? {
            history: tab.nav.openFileHistory,
            blame: tab.nav.openFileBlame,
            compareHead: tab.nav.compareWithHead,
            stash: tab.nav.openStashFiles,
            ignore: tab.nav.openIgnore,
          }
        : {}),
  );

  const lockByPath = $derived(new Map(locks.map((l) => [l.path, l])));

  const main = $derived(lists[0]);
  const filtered = $derived(lists.some((l) => l.paths.length !== l.total) || exts.size > 0);

  /** Rows drawn per list at first, and added each time the list scrolls near its end:
   * 9,000 rows cost ~0.5 s to draw on every status read (they are all still selectable,
   * stageable and counted; only drawing waits). */
  const ROWS_STEP = 300;
  let shown = $state<Record<string, number>>({});
  let bodyEl = $state<HTMLElement | null>(null);
  let lastRoot = "";
  const shownOf = (title: string) => shown[title] ?? ROWS_STEP;

  $effect(() => {
    const root = status.root;
    const empty = status.entries.length === 0;
    untrack(() => {
      if (root !== lastRoot || empty) {
        lastRoot = root;
        shown = {};
      }
    });
  });

  function showMore(title: string) {
    shown[title] = shownOf(title) + ROWS_STEP;
  }

  // The selected row is always drawn (arrow keys can move past the drawn rows).
  $effect(() => {
    const path = selected?.path;
    if (!path) {
      return;
    }
    for (const g of lists) {
      const at = g.rows.findIndex((r) => r.kind === "file" && r.item.entry.path === path);
      if (at >= shownOf(g.title)) {
        shown[g.title] = (Math.floor(at / ROWS_STEP) + 1) * ROWS_STEP;
      }
    }
  });

  // And in view. Only a new selection scrolls, not a status read.
  const selectedKey = $derived(selected ? fileKey(selected.path, selected.side) : null);
  $effect(() => {
    if (selectedKey) {
      settled().then(() => bodyEl?.querySelector("[data-file-row].current")?.scrollIntoView?.({ block: "nearest" }));
    }
  });

  /** Calls `load` when the element comes near view, again while it stays there. */
  function nearView(load: () => void) {
    return (el: HTMLElement) => {
      if (typeof IntersectionObserver === "undefined") {
        return;
      }
      const io = new IntersectionObserver((entries) => entries.some((e) => e.isIntersecting) && load(), {
        root: bodyEl,
        rootMargin: "400px",
      });
      io.observe(el);
      return () => io.disconnect();
    };
  }

  let menu = $state<OpenMenu | null>(null);
  const waiting = $derived(busy ? "another action is running" : null);

  function openFolderMenu(event: MouseEvent, row: Extract<Row, { kind: "dir" }>, title: ListTitle) {
    event.preventDefault();
    const { paths } = row;
    const side = pane === "all" ? null : VERBS[title].side;
    const ticked = pane === "all" ? tickState(entriesOf(paths)) : null;
    const verb = ticked ? (ticked === "on" ? "Unstage" : "Stage") : VERBS[title].verb;
    const { stash } = fileActions;
    const n = plural(paths.length, "file");
    menu = {
      ...menuPosition(event),
      title: `${fileName(row.path)}/`,
      detail: n,
      items: grouped(
        [
          { label: `${verb} ${n}`, why: title === "Conflicts" ? waiting : null, run: () => (ticked ? tick(paths, ticked) : act(title, paths)) },
          ...(side && stash ? [{ label: `Stash only ${paths.length === 1 ? "this file" : `these ${paths.length} files`}…`, why: waiting, run: () => stash(paths) }] : []),
        ],
        [{ label: row.open ? "Fold" : "Unfold", run: () => onfold?.(row.key, !row.open) }],
        launchItems(status.root, row.path, onlaunchfail ?? console.error),
        side === "unstaged" && ondiscard ? [{ label: `Discard ${n}…`, danger: true, why: waiting, run: () => ondiscard(paths) }] : [],
      ),
    };
  }

  function openFileMenu(event: MouseEvent, row: Extract<Row, { kind: "file" }>, title: ListTitle) {
    event.preventDefault();
    const { item, side } = row;
    const { entry } = item;
    const { path } = entry;
    const onDisk = entry.worktree !== "deleted" && !(entry.index === "deleted" && entry.worktree === null);
    const untracked = entry.kind === "untracked";
    const many = side ? pickedPaths(selectedKeys ?? new Set(), side) : [];
    const picked = many.length > 1 && many.includes(path) ? many : null;
    const batch = picked ?? itemPaths(item);
    const count = picked ? ` ${picked.length}` : "";
    const { history, blame, compareHead, stash, ignore } = fileActions;

    const work: MenuItem[] = [
      {
        label: `${side === "staged" ? "Unstage" : VERBS[title].verb}${count}`,
        hint: side ? "Space" : undefined,
        why: side ? null : waiting,
        run: () => act(side === "staged" ? "Staged" : title, batch),
      },
    ];
    if (side && stash) {
      work.push({
        label: picked ? `Stash only these ${picked.length} files…` : "Stash only this file…",
        why: waiting,
        run: () => stash(picked ?? [path]),
      });
    }

    const look: MenuItem[] = side && picked ? compareItems(picked, side) : [];
    if (!untracked && history) {
      look.push({ label: "File history", run: () => history(path) });
    }
    if (!untracked && blame) {
      look.push({ label: "Blame", run: () => blame(path) });
    }
    if (!untracked && side && compareHead && status.head.kind !== "unborn") {
      look.push({ label: "Compare with HEAD", run: () => compareHead(path) });
    }

    const guard: MenuItem[] = [];
    const lock = lockByPath.get(path);
    if (locksSupported && lock && onunlock) {
      guard.push({ label: lock.ours ? "Unlock file" : "Force unlock…", danger: !lock.ours, why: waiting, run: () => onunlock(path, !lock.ours) });
    } else if (locksSupported && !lock && onlock && entry.lfs) {
      guard.push({ label: "Lock file", why: waiting, run: () => onlock(path) });
    }
    if (untracked && ignore) {
      guard.push({ label: "Ignore…", why: waiting, run: () => ignore(path) });
    }

    const away: MenuItem[] =
      side === "unstaged" && ondiscard
        ? [{ label: picked ? `Discard${count}…` : "Discard changes…", hint: "Shift+⌫", danger: true, why: waiting, run: () => ondiscard(batch) }]
        : [];

    menu = {
      ...menuPosition(event),
      title: picked ? plural(picked.length, "file") : fileName(path),
      items: grouped(work, look, guard, launchItems(status.root, path, onlaunchfail ?? console.error, { onDisk }), away),
    };
  }

  function compareItems(picked: string[], side: Side): MenuItem[] {
    if (!oncompare) {
      return [];
    }
    const ok = canCompare(picked);
    return [{ label: `Compare ${picked.length} files`, why: ok ? null : "not one kind", run: () => oncompare(picked, side) }];
  }

  function isRowSelected(path: string, side: Side | null): boolean {
    if (!side) {
      return false;
    }
    if (selectedKeys && selectedKeys.size > 0) {
      return selectedKeys.has(fileKey(path, side));
    }
    return selected?.path === path && selected.side === side;
  }

  const overlapOf = $derived(overlapLookup(overlap));
  const ownOrder = $derived(givenOrder ?? fileOrder(status));
  /** The side the header's actions work on; the Ticks pane has none. */
  const paneSide: Side | null = $derived(pane === "staged" ? "staged" : pane === "changes" ? "unstaged" : null);

  /** Two or more rows selected in this pane: their actions take the header's "all" spot. */
  const multiPaths = $derived(
    paneSide && selectedKeys && selectedKeys.size > 1 ? selectedPathsForSide(ownOrder, selectedKeys, paneSide) : [],
  );

  function batchFor(item: Item, side: Side | null): string[] {
    const path = item.entry.path;
    if (side && side === paneSide && multiPaths.length > 1 && selectedKeys?.has(fileKey(path, side))) {
      return multiPaths;
    }
    return itemPaths(item);
  }

  const VERBS: Record<ListTitle, { verb: string; all: string | null; side: Side | null }> = {
    Staged: { verb: "Unstage", all: "Unstage", side: "staged" },
    Changes: { verb: "Stage", all: "Stage", side: "unstaged" },
    Untracked: { verb: "Stage", all: "Stage", side: "unstaged" },
    Conflicts: { verb: "Mark resolved", all: null, side: null },
  };

  function act(title: ListTitle, paths: string[]) {
    (title === "Staged" ? onunstage : onstage)(paths);
  }

  function letter(entry: Entry, title: ListTitle): string {
    if (title === "Conflicts") {
      return "!";
    }
    const change = title === "Staged" ? entry.index : pane === "all" ? (entry.worktree ?? entry.index) : entry.worktree;
    return change ? CHANGE_LETTER[change] : "?";
  }

  /** In the Ticks view: ticked = staged as a whole, half = some of it staged. A file with a write on
   *  its way counts as where it's going. */
  function tickState(entries: Entry[]): "on" | "off" | "part" {
    let on = 0;
    let part = 0;
    for (const e of entries) {
      const going = pending.get(e.path);
      if (going ? going.staged : e.index && !e.worktree) {
        on++;
      } else if (!going && e.index) {
        part++;
      }
    }
    return on === entries.length ? "on" : on + part === 0 ? "off" : "part";
  }

  const isPending = (paths: string[]) => pending.size > 0 && paths.some((p) => pending.has(p));

  const entryByPath = $derived(new Map(status.entries.map((e) => [e.path, e])));
  const entriesOf = (paths: string[]) => paths.map((p) => entryByPath.get(p)).filter((e): e is Entry => !!e);

  function tick(paths: string[], state: "on" | "off" | "part") {
    if (state === "on") {
      onunstage(paths);
    } else {
      onstage(stageable(status.entries, paths, pending));
    }
  }

  const stagedCount = $derived(status.entries.filter((e) => e.index).length);

  /** "Discard all" waits for a second click within 3 s. */
  const discardArmed = new ArmedConfirm();
  onDestroy(() => discardArmed.clear());

  function discardAllClick() {
    if (!discardArmed.confirm(true)) {
      return;
    }
    ondiscard?.(main.paths);
  }

  const countText = (l: PaneList) => (filtered ? `${l.paths.length} / ${l.total}` : `${l.total}`);
  const allLabel = (l: PaneList, verb: string) => (filtered ? `${verb} ${l.paths.length}` : `${verb} all`);

  function folderClick(e: MouseEvent, row: Extract<Row, { kind: "dir" }>) {
    const ctrl = e.ctrlKey || e.metaKey;
    const shift = e.shiftKey;
    const paths = row.items.filter((i) => sideIn(i.entry, pane)).map((i) => i.entry.path);
    if (!(ctrl || shift) || !onselectfolder || paths.length === 0) {
      onfold?.(row.key, !row.open);
      return;
    }
    // Every folder down to each file, so the picked rows are all drawn.
    const openKeys = new Set<string>();
    for (const path of paths) {
      for (let at = path.indexOf("/", row.path.length); at > 0; at = path.indexOf("/", at + 1)) {
        openKeys.add(`${pane}:${path.slice(0, at)}`);
      }
    }
    onselectfolder(paths, paneSide, [...openKeys], { ctrl, shift });
  }
</script>

<section class="pane" class:ticks={pane === "all"} aria-label={pane === "all" ? "Changes" : main.title}>
  <h2 class="grp">
    {main.title} <span class="count" class:filtered>{countText(main)}</span>
    {#if pane === "all"}
      <span class="r">{stagedCount} to commit</span>
    {:else if multiPaths.length > 1}
      <span class="sel-acts" role="group" aria-label="Selected files">
        {#if paneSide === "unstaged"}
          <button type="button" class="pri xxs" onclick={() => onstage(multiPaths)}>Stage {multiPaths.length}</button>
          {#if ondiscard}
            <button type="button" class="xxs" disabled={busy} onclick={() => ondiscard(multiPaths)}>Discard {multiPaths.length}</button>
          {/if}
        {:else}
          <button type="button" class="pri xxs" onclick={() => onunstage(multiPaths)}>Unstage {multiPaths.length}</button>
        {/if}
        {#if onclearselection}
          <button type="button" class="xxs" disabled={busy} onclick={onclearselection}>Clear</button>
        {/if}
      </span>
    {:else if main.paths.length}
      {#if paneSide === "unstaged" && ondiscard}
        <button
          class="bare all discard"
          class:armed={discardArmed.value}
          disabled={busy}
          title={discardArmed.value ? "Click again to discard every change in this list (Ctrl+Z undoes it)" : "Discard every change in this list"}
          aria-label={discardArmed.value ? `Confirm discard all (${main.title})` : `Discard all (${main.title})`}
          onclick={discardAllClick}>{discardArmed.value ? `Discard ${main.paths.length}?` : allLabel(main, "Discard")}</button
        >
      {/if}
      {@render allButton(main)}
    {/if}
  </h2>

  <div class="body" bind:this={bodyEl}>
    {#if lists.every((l) => l.paths.length === 0)}
      {#if lists.some((l) => l.total > 0) && onclearfilter}
        <p class="empty nomatch ab">No file matches the filter · <button type="button" class="bare link" onclick={onclearfilter}>Clear filter</button></p>
      {:else}
        <p class="empty ab">{pane === "staged" ? "Nothing staged · Space stages the selected file" : "No unstaged changes"}</p>
      {/if}
    {/if}

    {#each lists as group (group.title)}
      {@const verbs = VERBS[group.title]}
      {#if group !== main}
        <h3 class="grp sub">
          {group.title} <span class="count">{countText(group)}</span>
          {#if verbs.all && group.paths.length}
            {@render allButton(group)}
          {/if}
        </h3>
      {/if}
      {#if group.paths.length}
        <ul aria-label={group.title}>
          {#each group.rows.slice(0, shownOf(group.title)) as row (row.kind === "dir" ? row.key : row.item.entry.path)}
            {#if row.kind === "dir"}
              {@render dirRow(row, group)}
            {:else}
              {@render fileRow(row, group)}
            {/if}
          {/each}
          {#if group.rows.length > shownOf(group.title)}
            {@const more = group.rows.length - shownOf(group.title)}
            <li class="more" {@attach nearView(() => showMore(group.title))}>
              <button type="button" class="bare" onclick={() => showMore(group.title)}>{more.toLocaleString("en-US")} more…</button>
            </li>
          {/if}
        </ul>
      {/if}
    {/each}
  </div>
</section>

{#snippet checkbox(paths: string[], label: string)}
  {@const state = tickState(entriesOf(paths))}
  {@const pend = isPending(paths)}
  <button
    type="button"
    class="cb {state}"
    class:pend
    class:landed={!pend && landed.size > 0 && paths.some((p) => landed.has(p))}
    role="checkbox"
    aria-checked={state === "on" ? "true" : state === "part" ? "mixed" : "false"}
    aria-label={label}
    aria-busy={pend}
    onclick={(e) => {
      e.stopPropagation();
      tick(paths, state);
    }}><Icon name={state === "on" ? "boxOn" : state === "part" ? "boxPart" : "boxOff"} /></button
  >
{/snippet}

{#snippet fileRow(row: Extract<Row, { kind: "file" }>, group: PaneList)}
  {@const entry = row.item.entry}
  {@const path = entry.path}
  {@const side = row.side}
  {@const lock = lockByPath.get(path)}
  {@const lfs = entry.lfs}
  {@const rowSelected = isRowSelected(path, side)}
  {@const theirs = overlapOf(path)}
  {@const s = statOf(stats, entry, pane)}
  {@const verbs = VERBS[group.title]}
  <li
    class:selected={rowSelected}
    class:pend={isPending(itemPaths(row.item))}
    class:overlap-bad={theirs?.risk === "wontMerge"}
    class:nested={row.depth > 0}
    style:--depth={row.depth}
    oncontextmenu={(e) => openFileMenu(e, row, group.title)}
  >
    {#if pane === "all" && side}
      {@render checkbox(itemPaths(row.item), `Commit ${path}`)}
    {/if}
    <ChangeBadge letter={letter(entry, group.title)} />
    {#if side && onselectfile}
      <button
        class="bare path"
        data-file-row
        class:current={selected?.path === path && selected.side === side}
        aria-pressed={rowSelected}
        aria-label={path}
        title={path}
        onmousedown={(e) => {
          if (e.shiftKey) {
            e.preventDefault();
          }
        }}
        onclick={(e) => {
          const ctrl = e.ctrlKey || e.metaKey;
          const shift = e.shiftKey;
          if (ctrl || shift) {
            onselectfile(path, side, { ctrl, shift });
          } else {
            onselectfile(path, side);
          }
        }}
        ondblclick={onopenfile}><RowPath dir={row.dir} name={row.name} words={query.words} /></button
      >
    {:else}
      <span class="path" title={path}><RowPath dir={row.dir} name={row.name} words={query.words} /></span>
    {/if}
    {#if row.item.meta}
      <RowTag text="+meta" title="{row.item.meta.path} changed too; it stages with its asset" />
    {/if}
    {#if theirs}
      <OverlapMark file={theirs} />
    {/if}
    {#if lfs}
      <RowTag text="LFS" title="Tracked by Git LFS" />
    {/if}
    {#if s?.eolOnly}
      <RowTag text="line endings" title="Only line endings changed (CR / LF): nothing you would see" warn />
    {/if}
    {#if lock}
      <span class="lock-tag" class:theirs={!lock.ours} title="Locked by {lock.owner} since {lock.lockedAt}"
        ><LockIcon size={10} /> {lock.ours ? "Locked (you)" : `Locked by ${lock.owner}`}</span
      >
    {/if}
    {#if s && !lfs && !s.binary && !s.eolOnly}
      <LineStat added={s.added} removed={s.removed} />
    {/if}
    {#if locksSupported && (lock || lfs) && (onlock || onunlock)}
      {#if lock && onunlock}
        <button
          type="button"
          class="act"
          disabled={busy}
          aria-label="{lock.ours ? 'Unlock' : 'Force unlock'} {path}"
          title={lock.ours ? undefined : `Force unlock · held by ${lock.owner}`}
          onclick={() => onunlock(path, !lock.ours)}>{lock.ours ? "Unlock" : "Unlock…"}</button
        >
      {:else if !lock && onlock}
        <button type="button" class="act" disabled={busy} aria-label="Lock {path}" onclick={() => onlock(path)}>Lock</button>
      {/if}
    {/if}
    {#if side === "unstaged" && ondiscard}
      <button class="act" disabled={busy} aria-label="Discard {path}" onclick={() => ondiscard(batchFor(row.item, side))}>Discard</button>
    {/if}
    {#if pane !== "all" || group.title === "Conflicts"}
      <button
        class="act"
        disabled={busy && group.title === "Conflicts"}
        aria-label="{verbs.verb} {path}"
        onclick={() => act(group.title, batchFor(row.item, side))}
        >{verbs.verb}</button
      >
    {/if}
  </li>
{/snippet}

{#snippet dirRow(row: Extract<Row, { kind: "dir" }>, group: PaneList)}
  <li class="dirrow" class:nested={row.depth > 0} class:pend={isPending(row.paths)} style:--depth={row.depth} oncontextmenu={(e) => openFolderMenu(e, row, group.title)}>
    {#if pane === "all"}
      {@render checkbox(row.paths, `Commit ${row.path}`)}
    {/if}
    <FolderRow {row} onclick={(e) => folderClick(e, row)} />
    {#if pane !== "all"}
      <button class="act" disabled={busy && group.title === "Conflicts"} aria-label="{VERBS[group.title].verb} {row.path}/" onclick={() => act(group.title, row.paths)}
        >{VERBS[group.title].verb} {row.paths.length}</button
      >
    {/if}
  </li>
{/snippet}

{#snippet allButton(group: PaneList)}
  {@const verbs = VERBS[group.title]}
  {#if verbs.all}
    <button class="bare all" aria-label="{verbs.all} all ({group.title})" onclick={() => act(group.title, group.paths)}
      >{allLabel(group, verbs.all)}</button
    >
  {/if}
{/snippet}

{#if menu}
  <ContextMenu {...menu} onclose={() => (menu = null)} />
{/if}

<style>
  .pane {
    display: flex;
    flex-direction: column;
    height: 100%;
    min-height: 0;
  }
  .body {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
  }
  h2,
  h3 {
    margin: 0;
    flex: none;
  }
  h2.grp {
    border-top-color: transparent;
  }
  .grp.sub {
    height: 20px;
    font-size: 9.5px;
    background: none;
    border-block: 0;
  }
  .count {
    font-weight: 400;
  }
  .count.filtered {
    color: var(--l0);
  }
  .all {
    border: 0;
    background: transparent;
    padding: 0;
    height: auto;
    margin-left: auto;
    text-transform: none;
    letter-spacing: 0;
    font: 500 11px var(--body);
    color: var(--l0);
    cursor: default;
  }
  .all:hover:not(:disabled) {
    text-decoration: underline;
  }
  .all:disabled {
    color: var(--muted);
  }
  .discard + .all {
    margin-left: 10px;
  }
  .discard:not(:disabled) {
    color: var(--muted);
  }
  .discard.armed:not(:disabled) {
    color: var(--bad-ink);
    font-weight: 600;
  }
  .empty {
    display: grid;
    gap: 2px;
    margin: 0;
    padding: 8px 10px;
  }
  .empty.nomatch {
    display: block;
    white-space: nowrap;
  }
  .link {
    display: inline;
    padding: 0;
    color: var(--l0);
    font: inherit;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 2px 0;
  }
  li {
    display: flex;
    align-items: center;
    gap: 6px;
    height: var(--row-h, 24px);
    padding: 0 6px 0 calc(10px + var(--depth, 0) * 14px);
    position: relative;
  }
  /* A guide line under each open folder's chevron. */
  li.nested::before {
    content: "";
    position: absolute;
    top: 0;
    bottom: 0;
    left: 15px;
    width: calc(var(--depth) * 14px - 5px);
    background: linear-gradient(to right, var(--line) 1px, transparent 1px) 0 0 / 14px 100% repeat-x;
    pointer-events: none;
  }
  li:hover {
    background: var(--hover);
  }
  li.selected,
  li:has(.current) {
    background: var(--sel);
  }
  li.selected:has(.current) {
    box-shadow: inset 2px 0 0 var(--l0);
  }
  .sel-acts,
  .grp .r {
    margin-left: auto;
    display: flex;
    align-items: center;
    gap: 6px;
    text-transform: none;
    letter-spacing: 0;
  }
  .path {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  button.path {
    border: 0;
    background: transparent;
    padding: 0;
    height: auto;
    font: inherit;
    color: inherit;
    text-align: left;
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    cursor: default;
  }
  /* The box is an icon (boxOff / boxOn / boxPart) on the row's line, so it sits on the name's capitals. */
  .cb {
    flex: none;
    display: inline-flex;
    height: auto;
    padding: 0;
    border: 0;
    background: transparent;
    font: inherit;
    color: var(--muted);
    --icon-on: var(--on-l0);
  }
  .cb.on,
  .cb.part {
    color: var(--l0);
  }
  /* Ghost ticks (docs/lab/ticks.html A): a box whose write is on its way shows where it's going,
     breathing until the write lands, then settles in. List and Tree breathe the file's row instead. */
  .cb.pend :global(svg),
  .pane:not(.ticks) .pend > :global(:is(.badge, .path, .fold)) {
    animation: breathe 1s ease-in-out infinite;
  }
  .cb.landed :global(svg) {
    animation: land 0.22s ease-out;
  }
  @keyframes breathe {
    0%,
    100% {
      opacity: 0.3;
    }
    50% {
      opacity: 0.85;
    }
  }
  @keyframes land {
    0% {
      scale: 0.7;
      opacity: 0.6;
    }
    60% {
      scale: 1.12;
    }
    100% {
      scale: 1;
      opacity: 1;
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .cb.pend :global(svg),
    .pane:not(.ticks) .pend > :global(:is(.badge, .path, .fold)) {
      animation: none;
      opacity: 0.5;
    }
    .cb.landed :global(svg) {
      animation: none;
    }
  }
  .lock-tag {
    flex: none;
    font: 10.5px var(--body);
    padding: 0 5px;
    border-radius: 3px;
    background: var(--sel);
    color: var(--l0);
  }
  li.more button {
    color: var(--muted);
    font-size: 11.5px;
    padding: 0 6px;
  }
  li.overlap-bad:not(.selected) {
    background: color-mix(in srgb, var(--bad) 45%, transparent);
  }
  .lock-tag.theirs {
    background: var(--warn);
    color: var(--warn-ink);
  }
  /* Hidden until hover, focus, or selection; collapse width (and the row's gap) so filenames aren't
     truncated and the counts line up. */
  .act {
    height: 20px;
    max-width: 0;
    margin-left: -6px;
    overflow: hidden;
    padding: 0;
    border-width: 0;
    font-size: 11px;
    opacity: 0;
  }
  li:hover .act,
  li:focus-within .act,
  li.selected .act,
  .act:focus-visible {
    max-width: 140px;
    margin-left: 0;
    padding: 0 7px;
    border-width: 1px;
    opacity: 1;
  }
  li:hover :global(.stat),
  li:focus-within :global(.stat),
  li.selected :global(.stat) {
    display: none;
  }
</style>
