<script lang="ts">
  import { onMount, tick, type Snippet } from "svelte";
  import type { CommitDetail, FileDiff, FileStat, UnityYamlDiff } from "$lib/api";
  import { chipCounts, revisionEntries, revisionList, visibleFiles, type ChangesView, type Row } from "$lib/changes/rows";
  import { revisionFilterFor } from "$lib/changes/state.svelte";
  import { inTextField, isFindKey } from "$lib/keys";
  import { launchItems } from "$lib/launch";
  import type { ModelSide } from "$lib/model/open";
  import { clampList, commitListsHeight, SPLIT_PX } from "$lib/changes/inspector";
  import { prefs, setChangesView, setPaneSize } from "$lib/prefs.svelte";
  import ChangesBar from "$lib/components/working/ChangesBar.svelte";
  import { grouped, type MenuItem } from "$lib/menu";
  import ContextMenu from "$lib/components/chrome/ContextMenu.svelte";
  import DiffBar from "$lib/components/working/DiffBar.svelte";
  import type { PickedFile } from "$lib/compare/files";
  import { canCompare } from "$lib/viewers/route";
  import { applyFileClick, applyFolderClick, pickedPaths, singleFileSelection, type FileSelection } from "$lib/changes/working";
  import FileCompare from "$lib/components/compare/FileCompare.svelte";
  import FileDiffPane from "$lib/components/working/FileDiffPane.svelte";
  import RevisionFiles from "./RevisionFiles.svelte";
  import Splitter from "$lib/components/chrome/Splitter.svelte";
  import Icon from "$lib/components/chrome/Icon.svelte";
  import { provideViewerSlot } from "$lib/viewers/slot.svelte";
  import { whileFresh } from "$lib/whileFresh";

  provideViewerSlot();

  let {
    repoId,
    kind,
    tag,
    revision,
    load,
    loadStats,
    loadDiff,
    loadUnity,
    versions,
    filesLabel,
    root = null,
    onlaunchfail,
    onhistory,
    onblame,
    onclose,
    card,
    actions,
    findQuery = null,
    foldDiff = false,
    suspended = false,
  }: {
    /** The history's find query: the first file whose path matches opens first, scrolled to, letters marked. */
    findQuery?: string | null;
    repoId: number;
    /** What is shown ("Commit", "Stash"): the region's name and the header's word. */
    kind: string;
    /** Its short name in the header. */
    tag: string;
    /** Names the revision. It loads once: key this component by it, as clearing it under an open viewer crashes the viewer. */
    revision: string;
    load: () => Promise<CommitDetail>;
    /** Lines added and removed per file; the rows show them once they arrive. */
    loadStats: () => Promise<FileStat[]>;
    loadDiff: (path: string, ignoreWs: boolean) => Promise<FileDiff>;
    loadUnity?: (path: string) => Promise<UnityYamlDiff>;
    /** A file's two versions, for the visual viewers and image diffs. */
    versions: (detail: CommitDetail) => { before: ModelSide | null; after: ModelSide };
    filesLabel: string;
    /** The work tree, for the file rows' Explorer / terminal / editor menu. */
    root?: string | null;
    onlaunchfail?: (err: unknown) => void;
    onhistory?: (path: string) => void;
    onblame?: (path: string, rev: string) => void;
    onclose: () => void;
    /** The revision's own card: message and people, or a stash's actions. */
    card: Snippet<[CommitDetail]>;
    /** One row of buttons under the diff. */
    actions?: (detail: CommitDetail) => MenuItem[];
    /** A short or stacked window (R14): the diff opens over the file list on a click, as in the working copy. */
    foldDiff?: boolean;
    /** A dialog is open over the page: Esc is its. */
    suspended?: boolean;
  } = $props();

  let detail = $state.raw<CommitDetail | null>(null);
  let stats = $state.raw<ReadonlyMap<string, FileStat>>(new Map());
  let file = $state<string | null>(null);
  let error = $state<string | null>(null);

  /** List or Tree, the working copy's choice (Ticks draws the tree); the filter is the details' own (Max 2026-12-10). */
  const VIEWS: readonly ChangesView[] = ["list", "tree"];
  const view = $derived<ChangesView>(prefs.changesView === "list" ? "list" : "tree");
  const filter = $derived(revisionFilterFor(repoId));
  const entries = $derived(detail ? revisionEntries(detail.files) : []);
  const list = $derived(revisionList(entries, { view, query: filter.query, exts: filter.exts, stats, folds: filter.folds }));
  const chips = $derived(chipCounts({ entries }, true));
  /** The rows Ctrl / Shift-click spans, as drawn. Every file sits on the one "staged" side. */
  const order = $derived(visibleFiles([list]));
  let bar = $state<ReturnType<typeof ChangesBar> | null>(null);

  onMount(() =>
    whileFresh(
      load(),
      (d) => {
        detail = d;
        const q = findQuery?.trim().toLowerCase();
        const match = q ? d.files.find((f) => f.path.toLowerCase().includes(q)) : undefined;
        file = match?.path ?? order[0]?.path ?? d.files[0]?.path ?? null;
        if (match) {
          tick().then(() => detailEl?.querySelector(".file-rows .current")?.scrollIntoView?.({ block: "nearest" }));
        }
      },
      (err) => (error = String(err)),
    ),
  );
  onMount(() =>
    whileFresh(
      loadStats(),
      (s) => (stats = new Map(s.map((x) => [x.path, x]))),
      (err) => console.error(`Line counts of ${kind.toLowerCase()} ${tag}:`, err),
    ),
  );

  const sides = $derived(detail ? versions(detail) : null);
  let diffPane = $state<ReturnType<typeof FileDiffPane> | null>(null);
  const split = $derived(diffPane?.isSplit() ?? false);
  const text = $derived(diffPane?.isText() ?? false);

  /** Ctrl / Shift-click picks several files, as in the working copy (one list, so one side). */
  let picks = $state.raw<FileSelection>(singleFileSelection(null));
  const picked = $derived(pickedPaths(picks.keys, "staged"));
  let comparing = $state.raw<PickedFile[] | null>(null);

  /** With `foldDiff`: the diff is open over the list. */
  let diffOpen = $state(false);
  const overList = $derived(foldDiff && diffOpen);

  /** Takes Esc before the tab's own, which would close the details. */
  function onEscape(event: KeyboardEvent) {
    const { target } = event;
    const elsewhere = target instanceof Node && target !== document.body && !detailEl?.contains(target);
    // A viewer that fills the window goes back into the pane first.
    const filled = detailEl?.querySelector(".viewer.expanded");
    if (event.key !== "Escape" || suspended || !overList || elsewhere || filled || inTextField(target)) {
      return;
    }
    event.preventDefault();
    event.stopPropagation();
    diffOpen = false;
  }

  function applyPicks(next: FileSelection) {
    picks = next;
    file = picks.active?.path ?? file;
    if (picks.keys.size < 2) {
      comparing = null;
    }
  }

  const currentPicks = () => (picks.keys.size || !file ? picks : singleFileSelection({ path: file, side: "staged" }));

  function clickFile(event: MouseEvent, path: string) {
    const mods = { ctrl: event.ctrlKey || event.metaKey, shift: event.shiftKey };
    applyPicks(applyFileClick(order, currentPicks(), { path, side: "staged" }, mods));
    diffOpen = !mods.ctrl && !mods.shift;
  }

  /** A plain click folds; Ctrl / Shift-click picks every file inside, opening the folders on the way. */
  function clickFolder(event: MouseEvent, row: Extract<Row, { kind: "dir" }>) {
    const mods = { ctrl: event.ctrlKey || event.metaKey, shift: event.shiftKey };
    const paths = row.items.map((i) => i.entry.path);
    if (!(mods.ctrl || mods.shift)) {
      filter.setFold(row.key, !row.open);
      return;
    }
    const pane = row.key.slice(0, -row.path.length);
    const openKeys = new Set([row.key]);
    for (const path of paths) {
      for (let at = path.indexOf("/", row.path.length + 1); at > 0; at = path.indexOf("/", at + 1)) {
        openKeys.add(pane + path.slice(0, at));
      }
    }
    filter.openFolds(openKeys);
    const inside = new Set(paths);
    applyPicks(applyFolderClick(order, currentPicks(), order.filter((f) => inside.has(f.path)), mods));
  }

  /** Ctrl+F with focus in the details filters their files; elsewhere it finds in the history. */
  function filterKey(el: HTMLElement) {
    const onkey = (e: KeyboardEvent) => {
      if (isFindKey(e) && bar) {
        e.preventDefault();
        e.stopPropagation();
        bar.focus();
      }
    };
    el.addEventListener("keydown", onkey);
    return () => el.removeEventListener("keydown", onkey);
  }

  function compareItems(path: string): MenuItem[] {
    if (picked.length < 2 || !picked.includes(path) || !detail || !sides) {
      return [];
    }
    const ok = canCompare(picked);
    const { before, after } = sides;
    const changes = new Map(detail.files.map((f) => [f.path, f.change]));
    const at = (p: string) => (changes.get(p) === "deleted" && before ? before.at : after.at);
    const files = picked.map((p) => ({ path: p, at: at(p) }));
    const run = () => {
      comparing = files;
      diffOpen = true;
    };
    return [{ label: `Compare ${picked.length} files`, hint: ok ? undefined : "not one kind", disabled: !ok, run }];
  }

  /** How many actions a short window shows; the rest wait behind ⋯. */
  const SHOWN_ACTIONS = 3;
  const actionItems = $derived(detail && actions ? actions(detail) : []);
  const shownActions = $derived(foldDiff ? actionItems.slice(0, SHOWN_ACTIONS) : actionItems);
  const moreActions = $derived(actionItems.slice(shownActions.length));

  let menu = $state<{ x: number; y: number; right?: boolean; items: MenuItem[] } | null>(null);

  function openMoreActions(event: MouseEvent & { currentTarget: HTMLElement }) {
    const box = event.currentTarget.getBoundingClientRect();
    menu = { x: box.right, y: box.bottom + 2, right: true, items: moreActions };
  }

  function openFileMenu(event: MouseEvent, path: string) {
    const look: MenuItem[] = compareItems(path);
    if (onhistory) {
      look.push({ label: "File history", run: () => onhistory(path) });
    }
    if (onblame && detail) {
      const rev = detail.id;
      look.push({ label: "Blame", run: () => onblame(path, rev) });
    }
    const items = grouped(look, root ? launchItems(root, path, onlaunchfail ?? console.error) : []);
    if (!items.length) {
      return;
    }
    event.preventDefault();
    menu = { x: event.clientX, y: event.clientY, items };
  }

  let detailEl = $state<HTMLElement | null>(null);

  /** Header, splitter, the smallest diff and the actions row. */
  const REST_PX = 28 + SPLIT_PX + 120 + 34;

  function resizeLists(h: number) {
    setPaneSize("commitListsHeight", clampList(h, detailEl?.clientHeight || 800, REST_PX));
  }
</script>

<svelte:window onkeydowncapture={onEscape} />

<section
  class="detail insp-wide"
  class:fold={foldDiff}
  class:open={overList}
  bind:this={detailEl}
  aria-label={kind}
  {@attach filterKey}
>
  <div class="ph">
    {kind} <span class="ct">· {tag}</span>
    <span class="r">
      <button class="xs" onclick={onclose} aria-label="Back to working copy" title="Esc in the graph"><Icon name="close" /> <span>Close</span></button>
    </span>
  </div>

  {#if error}
    <p role="alert" class="pad">{error}</p>
  {/if}

  {#if detail}
    <div class="meta-col" style:--h="{commitListsHeight()}px">
      <div class="card">
        <div class="cbd">{@render card(detail)}</div>
      </div>

      <ChangesBar bind:this={bar} {filter} {view} {chips} views={VIEWS} label="File view" onview={setChangesView} />
      <div class="grp">
        {#if filter.active}<span class="filtered">{list.paths.length} / {list.total}</span>{:else}{list.total}{/if}
        {list.total === 1 ? "file" : "files"}
      </div>
      <RevisionFiles
        {list}
        {stats}
        current={file}
        {picked}
        {findQuery}
        words={filter.query.words}
        label={filesLabel}
        onfile={clickFile}
        onfolder={clickFolder}
        onmenu={openFileMenu}
        onclearfilter={() => filter.clear()}
      />
    </div>

    <Splitter
      orientation="horizontal"
      label="Resize changed files list"
      class="cd-split"
      measure={commitListsHeight}
      onmove={(from, d) => resizeLists(from + d)}
      onreset={() => setPaneSize("commitListsHeight", null)}
    />

    <div class="diff-col">
      {#if comparing}
        <FileCompare
          {repoId}
          files={comparing}
          onclose={() => {
            comparing = null;
            diffOpen = false;
          }}
        />
      {:else if file && sides}
        {@const path = file}
        {@const rev = detail.id}
        <DiffBar
          {path}
          {text}
          {split}
          onhistory={onhistory && (() => onhistory(path))}
          onblame={onblame && (() => onblame(path, rev))}
          onback={overList ? () => (diffOpen = false) : undefined}
        />
        <FileDiffPane
          bind:this={diffPane}
          {repoId}
          {path}
          version={revision}
          load={(ws) => loadDiff(path, ws)}
          loadUnity={loadUnity && (() => loadUnity(path))}
          before={sides.before}
          after={sides.after}
        />
      {/if}
    </div>
    {#if actions}
      <div class="acts" role="group" aria-label="{kind} actions">
        {#each shownActions as item (item.label)}
          <button type="button" disabled={item.disabled || !!item.why} title={item.why ?? item.hint} onclick={item.run}>{item.label}</button>
        {/each}
        {#if moreActions.length}
          <button type="button" aria-label="More actions" title="More actions" aria-haspopup="menu" onclick={openMoreActions}><Icon name="more" /></button>
        {/if}
      </div>
    {/if}
  {:else if !error}
    <p class="note">Loading…</p>
  {/if}
</section>

{#if menu}
  <ContextMenu {...menu} onclose={() => (menu = null)} />
{/if}

<style>
  .detail {
    display: flex;
    flex-direction: column;
    min-height: 0;
    height: 100%;
  }
  .meta-col {
    display: flex;
    flex-direction: column;
    flex: 0 1 var(--h);
    min-height: 60px;
    overflow: hidden;
  }
  .meta-col .card {
    flex: none;
  }
  .diff-col {
    display: flex;
    flex-direction: column;
    flex: 1 1 0;
    min-height: 120px;
    overflow: hidden;
  }
  .fold > :global(.cd-split),
  .fold:not(.open) > .diff-col,
  .fold.open > .meta-col,
  .fold.open > .acts {
    display: none;
  }
  .fold > .meta-col {
    flex: 1 1 0;
  }
  .fold > .diff-col {
    min-height: 0;
  }
  .acts {
    flex: none;
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    padding: 6px 10px;
    border-top: 1px solid var(--line);
  }
  .acts button {
    height: 22px;
    padding: 0 9px;
    font-size: 11.5px;
  }
  .diff-col > :global(*:not(.fbar)) {
    flex: 1;
    min-height: 0;
  }
  .pad,
  .note {
    padding: 0 10px;
    color: var(--muted);
  }
  .filtered {
    color: var(--l0);
  }
  @media (min-width: 2400px) {
    .acts {
      grid-area: 3 / 1;
    }
    :global(.cd-split) {
      display: none;
    }
    .diff-col {
      grid-area: 2 / 2 / 4 / 3;
      border-left: 1px solid var(--line);
    }
  }
</style>
