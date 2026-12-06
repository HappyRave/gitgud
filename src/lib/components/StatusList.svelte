<script lang="ts">
  import { untrack } from "svelte";
  import type { Entry, LfsLock, Overlap, Side, Status } from "$lib/api";
  import { CHANGE_LETTER } from "$lib/changes";
  import { launchItems } from "$lib/launch";
  import { lfsMatcher } from "$lib/unity";
  import { overlapLookup } from "$lib/overlap/radar";
  import ContextMenu, { type MenuItem } from "./ContextMenu.svelte";
  import { fileKey, fileOrder, selectedPathsForSide } from "$lib/working";
  import LockIcon from "./LockIcon.svelte";
  import OverlapMark from "./OverlapMark.svelte";

  let {
    status,
    pane = "changes",
    busy = false,
    selected = null,
    selectedKeys = null,
    lastAction = null,
    locks = [],
    lfsPatterns = [],
    order: givenOrder,
    isLfs: givenIsLfs,
    locksSupported = false,
    overlap = null,
    onlaunchfail,
    onstage,
    onunstage,
    onselectfile,
    onclearselection,
    ondiscard,
    onlock,
    onunlock,
  }: {
    status: Status;
    /** Changes (with untracked files and conflicts) or Staged. */
    pane?: "changes" | "staged";
    busy?: boolean;
    /** The file whose diff is shown, and on which side. */
    selected?: { path: string; side: Side } | null;
    /** All selected rows (`${side}:${path}`) when multi-selecting. */
    selectedKeys?: ReadonlySet<string> | null;
    /** What Ctrl+Z would undo, named on the clean state (R1 state 5). */
    lastAction?: string | null;
    locks?: LfsLock[];
    lfsPatterns?: string[];
    order?: { path: string; side: Side }[];
    isLfs?: (path: string) => boolean;
    locksSupported?: boolean;
    /** Files also changed on the upstream (R11 overlap radar), marked on their rows. */
    overlap?: Overlap | null;
    /** A file menu's Explorer / terminal / editor action failed. */
    onlaunchfail?: (message: string) => void;
    onstage: (paths: string[]) => void;
    onunstage: (paths: string[]) => void;
    onselectfile?: (path: string, side: Side, mods?: { ctrl: boolean; shift: boolean }) => void;
    onclearselection?: () => void;
    /** Throws away unstaged changes; undoable with Ctrl+Z. */
    ondiscard?: (paths: string[]) => void;
    onlock?: (path: string) => void;
    onunlock?: (path: string, force: boolean) => void;
  } = $props();

  const lockByPath = $derived(new Map(locks.map((l) => [l.path, l])));

  /** Rows drawn per group at first, and added each time the list scrolls near its end:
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
      const at = g.rows.findIndex((e) => e.path === path);
      if (at >= shownOf(g.title)) {
        shown[g.title] = (Math.floor(at / ROWS_STEP) + 1) * ROWS_STEP;
      }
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

  let fileMenu = $state<{ x: number; y: number; items: MenuItem[] } | null>(null);

  function openFileMenu(event: MouseEvent, entry: Entry) {
    event.preventDefault();
    const fail = (m: string) => (onlaunchfail ? onlaunchfail(m) : console.error(m));
    const onDisk = entry.worktree !== "deleted" && !(entry.index === "deleted" && entry.worktree === null);
    fileMenu = { x: event.clientX, y: event.clientY, items: launchItems(status.root, entry.path, fail, { onDisk }) };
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
  const paneSide: Side = $derived(pane === "staged" ? "staged" : "unstaged");

  /** Two or more rows selected in this pane: their actions take the header's "all" spot. */
  const multiPaths = $derived(selectedKeys && selectedKeys.size > 1 ? selectedPathsForSide(ownOrder, selectedKeys, paneSide) : []);

  function batchFor(path: string, side: Side | null): string[] {
    if (side === paneSide && multiPaths.length > 1 && selectedKeys?.has(fileKey(path, side))) {
      return multiPaths;
    }
    return [path];
  }

  const ownIsLfs = $derived(givenIsLfs ?? lfsMatcher(lfsPatterns));
  const isLfsPath = (path: string) => ownIsLfs(path);

  interface List {
    title: string;
    rows: Entry[];
    change: (e: Entry) => string;
    verb: string;
    all: string | null;
    act: (paths: string[]) => void;
    side: Side | null;
  }

  const main: List = $derived(
    pane === "staged"
      ? {
          title: "Staged",
          rows: status.entries.filter((e) => e.index),
          change: (e: Entry) => CHANGE_LETTER[e.index!],
          verb: "Unstage",
          all: "Unstage all",
          act: onunstage,
          side: "staged",
        }
      : {
          title: "Changes",
          rows: status.entries.filter((e) => e.worktree),
          change: (e: Entry) => CHANGE_LETTER[e.worktree!],
          verb: "Stage",
          all: "Stage all",
          act: onstage,
          side: "unstaged",
        },
  );

  /** Lists under their own small header, after the pane's main list. */
  const subs: List[] = $derived(
    pane === "staged"
      ? []
      : [
          {
            title: "Untracked",
            rows: status.entries.filter((e) => e.kind === "untracked"),
            change: () => "?",
            verb: "Stage",
            all: "Stage all",
            act: onstage,
            side: "unstaged" as Side,
          },
          {
            title: "Conflicts",
            rows: status.entries.filter((e) => e.kind === "conflicted"),
            change: () => "!",
            verb: "Mark resolved",
            all: null,
            act: onstage,
            side: null,
          },
        ].filter((g) => g.rows.length > 0),
  );

  const lists = $derived([main, ...subs].filter((g) => g.rows.length > 0));

  /** "Discard all" waits for a second click within 3 s. */
  let discardArmed = $state(false);
  $effect(() => {
    if (discardArmed) {
      const timer = setTimeout(() => (discardArmed = false), 3000);
      return () => clearTimeout(timer);
    }
  });

  function discardAllClick() {
    if (!discardArmed) {
      discardArmed = true;
      return;
    }
    discardArmed = false;
    ondiscard?.(main.rows.map((e) => e.path));
  }
</script>

<section class="pane" aria-label={main.title}>
  <h2 class="grp">
    {main.title} <span class="count">{main.rows.length}</span>
    {#if multiPaths.length > 1}
      <span class="sel-acts" role="group" aria-label="Selected files">
        {#if paneSide === "unstaged"}
          <button type="button" class="pri sm" disabled={busy} onclick={() => onstage(multiPaths)}>Stage {multiPaths.length}</button>
          {#if ondiscard}
            <button type="button" class="sm" disabled={busy} onclick={() => ondiscard(multiPaths)}>Discard {multiPaths.length}</button>
          {/if}
        {:else}
          <button type="button" class="pri sm" disabled={busy} onclick={() => onunstage(multiPaths)}>Unstage {multiPaths.length}</button>
        {/if}
        {#if onclearselection}
          <button type="button" class="sm" disabled={busy} onclick={onclearselection}>Clear</button>
        {/if}
      </span>
    {:else if main.all && main.rows.length}
      {#if paneSide === "unstaged" && ondiscard}
        <button
          class="bare all discard"
          class:armed={discardArmed}
          disabled={busy}
          title={discardArmed ? "Click again to discard every change in this list (Ctrl+Z undoes it)" : "Discard every change in this list"}
          aria-label={discardArmed ? `Confirm discard all (${main.title})` : `Discard all (${main.title})`}
          onclick={discardAllClick}>{discardArmed ? `Discard ${main.rows.length}?` : "Discard all"}</button
        >
      {/if}
      {@render allButton(main)}
    {/if}
  </h2>

  <div class="body" bind:this={bodyEl}>
    {#if pane === "changes" && status.entries.length === 0}
      <div class="empty">
        <b>Nothing to commit, working tree clean.</b>
        {#if lastAction}
          <span class="ab">Last action: {lastAction} · Ctrl+Z undoes it</span>
        {/if}
      </div>
    {:else if lists.length === 0}
      <p class="empty ab">{pane === "staged" ? "Nothing staged · Space stages the selected file" : "No unstaged changes"}</p>
    {/if}

    {#each lists as group (group.title)}
      {#if group !== main}
        <h3 class="grp sub">
          {group.title} <span class="count">{group.rows.length}</span>
          {#if group.all}
            {@render allButton(group)}
          {/if}
        </h3>
      {/if}
      <ul aria-label={group.title}>
        {#each group.rows.slice(0, shownOf(group.title)) as entry (entry.path)}
          {@const letter = group.change(entry)}
          {@const cut = entry.path.lastIndexOf("/") + 1}
          {@const lock = lockByPath.get(entry.path)}
          {@const lfs = isLfsPath(entry.path)}
          {@const rowSelected = isRowSelected(entry.path, group.side)}
          {@const theirs = overlapOf(entry.path)}
          <li class:selected={rowSelected} class:overlap-bad={theirs?.risk === "wontMerge"} oncontextmenu={(e) => openFileMenu(e, entry)}>
            <span class="badge l-{letter === '?' ? 'q' : letter === '!' ? 'x' : letter}">{letter}</span>
            {#if group.side && onselectfile}
              {@const side = group.side}
              <button
                class="bare path"
                data-file-row
                class:current={selected?.path === entry.path && selected.side === side}
                aria-pressed={rowSelected}
                title={entry.path}
                onmousedown={(e) => {
                  if (e.shiftKey) {
                    e.preventDefault();
                  }
                }}
                onclick={(e) => {
                  const ctrl = e.ctrlKey || e.metaKey;
                  const shift = e.shiftKey;
                  if (ctrl || shift) {
                    onselectfile(entry.path, side, { ctrl, shift });
                  } else {
                    onselectfile(entry.path, side);
                  }
                }}><span class="dir">{entry.path.slice(0, cut)}</span>{entry.path.slice(cut)}</button
              >
            {:else}
              <span class="path" title={entry.path}><span class="dir">{entry.path.slice(0, cut)}</span>{entry.path.slice(cut)}</span>
            {/if}
            {#if theirs}
              <OverlapMark file={theirs} />
            {/if}
            {#if lfs}
              <span class="lfs-tag" title="Tracked by Git LFS">LFS</span>
            {/if}
            {#if lock}
              <span class="lock-tag" class:theirs={!lock.ours} title="Locked by {lock.owner} since {lock.lockedAt}"
                ><LockIcon size={10} /> {lock.ours ? "Locked (you)" : `Locked by ${lock.owner}`}</span
              >
            {/if}
            {#if locksSupported && (lock || lfs) && (onlock || onunlock)}
              {#if lock && onunlock}
                <button
                  type="button"
                  class="act"
                  disabled={busy}
                  aria-label="Unlock {entry.path}"
                  onclick={() => onunlock(entry.path, !lock.ours)}>Unlock</button
                >
              {:else if !lock && onlock}
                <button type="button" class="act" disabled={busy} aria-label="Lock {entry.path}" onclick={() => onlock(entry.path)}
                  >Lock</button
                >
              {/if}
            {/if}
            {#if group.side === "unstaged" && ondiscard}
              <button class="act" disabled={busy} aria-label="Discard {entry.path}" onclick={() => ondiscard(batchFor(entry.path, group.side))}
                >Discard</button
              >
            {/if}
            <button
              class="act"
              disabled={busy}
              aria-label="{group.verb} {entry.path}"
              onclick={() => group.act(batchFor(entry.path, group.side))}>{group.verb}</button
            >
          </li>
        {/each}
        {#if group.rows.length > shownOf(group.title)}
          {@const more = group.rows.length - shownOf(group.title)}
          <li class="more" {@attach nearView(() => showMore(group.title))}>
            <button type="button" class="bare" onclick={() => showMore(group.title)}>{more.toLocaleString("en-US")} more…</button>
          </li>
        {/if}
      </ul>
    {/each}
  </div>
</section>

{#snippet allButton(group: List)}
  <button class="bare all" disabled={busy} aria-label="{group.all} ({group.title})" onclick={() => group.act(group.rows.map((e) => e.path))}
    >{group.all}</button
  >
{/snippet}

{#if fileMenu}
  <ContextMenu x={fileMenu.x} y={fileMenu.y} items={fileMenu.items} onclose={() => (fileMenu = null)} />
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
    border-top: 0;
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
    padding: 0 6px 0 10px;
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
  .sel-acts {
    margin-left: auto;
    display: flex;
    align-items: center;
    gap: 6px;
    text-transform: none;
    letter-spacing: 0;
  }
  .sm {
    height: 18px;
    padding: 0 7px;
    font: 11px var(--body);
  }
  .badge {
    border: 0;
    background: transparent;
    padding: 0;
    height: auto;
    font: 600 10.5px var(--mono);
    width: 14px;
    text-align: center;
    flex: none;
    color: var(--muted);
  }
  .l-M,
  .l-T {
    color: var(--l4);
  }
  .l-A {
    color: var(--l2);
  }
  .l-D,
  .l-x {
    color: var(--bad-ink);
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
  .dir {
    color: var(--muted);
  }
  .lfs-tag {
    flex: none;
    font: 600 9.5px var(--mono);
    padding: 0 4px;
    border-radius: 3px;
    background: var(--hover);
    color: var(--muted);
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
  /* Hidden until hover, focus, or selection; collapse width so filenames aren't truncated. */
  .act {
    height: 20px;
    max-width: 0;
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
    padding: 0 7px;
    border-width: 1px;
    opacity: 1;
  }
</style>
