<script lang="ts">
  import { tick, untrack, type Snippet } from "svelte";
  import type { CommitDetail, FileDiff, FileStat, UnityYamlDiff } from "$lib/api";
  import { chipCounts, revisionEntries, revisionList, visibleFiles, type ChangesView, type Row } from "$lib/changes/rows";
  import { revisionFilterFor } from "$lib/changes/state.svelte";
  import { isFindKey } from "$lib/keys";
  import { launchItems } from "$lib/launch";
  import type { ModelSide } from "$lib/model/open";
  import { clampList, commitListsHeight, SPLIT_PX } from "$lib/inspector";
  import { prefs, setChangesView, setPaneSize } from "$lib/prefs.svelte";
  import ChangesBar from "$lib/components/working/ChangesBar.svelte";
  import ContextMenu, { grouped, type MenuItem } from "$lib/components/chrome/ContextMenu.svelte";
  import DiffBar from "$lib/components/working/DiffBar.svelte";
  import type { PickedFile } from "$lib/compare/files";
  import { canCompare } from "$lib/viewers/route";
  import { applyFileClick, applyFolderClick, pickedPaths, singleFileSelection, type FileSelection } from "$lib/working";
  import FileCompare from "$lib/components/compare/FileCompare.svelte";
  import FileDiffPane from "$lib/components/working/FileDiffPane.svelte";
  import RevisionFiles from "./RevisionFiles.svelte";
  import Splitter from "$lib/components/chrome/Splitter.svelte";
  import Icon from "$lib/components/chrome/Icon.svelte";
  import { provideViewerSlot } from "$lib/viewers/slot.svelte";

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
  }: {
    /** The history's find query: the first file whose path matches opens first, scrolled to, letters marked. */
    findQuery?: string | null;
    repoId: number;
    /** What is shown ("Commit", "Stash"): the region's name and the header's word. */
    kind: string;
    /** Its short name in the header. */
    tag: string;
    /** Names the revision; a new one loads again. */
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
    actions?: Snippet<[CommitDetail]>;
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

  $effect(() => {
    void revision;
    detail = null;
    stats = new Map();
    file = null;
    picks = singleFileSelection(null);
    comparing = null;
    error = null;
    let stale = false;
    untrack(load).then(
      (d) => {
        if (!stale) {
          detail = d;
          const q = untrack(() => findQuery)?.trim().toLowerCase();
          const match = q ? d.files.find((f) => f.path.toLowerCase().includes(q)) : undefined;
          file = match?.path ?? untrack(() => order)[0]?.path ?? d.files[0]?.path ?? null;
          if (match) {
            tick().then(() => detailEl?.querySelector(".files button.current")?.scrollIntoView?.({ block: "nearest" }));
          }
        }
      },
      (err) => {
        if (!stale) {
          error = String(err);
        }
      },
    );
    untrack(loadStats).then(
      (s) => {
        if (!stale) {
          stats = new Map(s.map((x) => [x.path, x]));
        }
      },
      (err) => console.error(`Line counts of ${kind.toLowerCase()} ${tag}:`, err),
    );
    return () => {
      stale = true;
    };
  });

  const sides = $derived(detail ? versions(detail) : null);
  let diffPane = $state<ReturnType<typeof FileDiffPane> | null>(null);
  const split = $derived(diffPane?.isSplit() ?? false);
  const text = $derived(diffPane?.isText() ?? false);

  /** Ctrl / Shift-click picks several files, as in the working copy (one list, so one side). */
  let picks = $state.raw<FileSelection>(singleFileSelection(null));
  const picked = $derived(pickedPaths(picks.keys, "staged"));
  let comparing = $state.raw<PickedFile[] | null>(null);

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
    return [{ label: `Compare ${picked.length} files`, hint: ok ? undefined : "not one kind", disabled: !ok, run: () => (comparing = files) }];
  }

  let fileMenu = $state<{ x: number; y: number; items: MenuItem[] } | null>(null);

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
    fileMenu = { x: event.clientX, y: event.clientY, items };
  }

  let detailEl = $state<HTMLElement | null>(null);
  let dragStart = 0;

  /** Header, splitter, the smallest diff and the actions row. */
  const REST_PX = 28 + SPLIT_PX + 120 + 34;

  function resizeLists(h: number) {
    setPaneSize("commitListsHeight", clampList(h, detailEl?.clientHeight || 800, REST_PX));
  }
</script>

<section class="detail insp-wide" bind:this={detailEl} aria-label={kind} {@attach filterKey}>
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
      onstart={() => (dragStart = commitListsHeight())}
      ondrag={(d) => resizeLists(dragStart + d)}
      onstep={(d) => resizeLists(commitListsHeight() + d)}
      onreset={() => setPaneSize("commitListsHeight", null)}
    />

    <div class="diff-col">
      {#if comparing}
        <FileCompare {repoId} files={comparing} onclose={() => (comparing = null)} />
      {:else if file && sides}
        {@const path = file}
        {@const rev = detail.id}
        <DiffBar
          {path}
          {text}
          {split}
          onhistory={onhistory && (() => onhistory(path))}
          onblame={onblame && (() => onblame(path, rev))}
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
      <div class="acts" role="group" aria-label="{kind} actions">{@render actions(detail)}</div>
    {/if}
  {:else if !error}
    <p class="note">Loading…</p>
  {/if}
</section>

{#if fileMenu}
  <ContextMenu x={fileMenu.x} y={fileMenu.y} items={fileMenu.items} onclose={() => (fileMenu = null)} />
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
  }
  .acts {
    flex: none;
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    padding: 6px 10px;
    border-top: 1px solid var(--line);
  }
  .acts :global(button) {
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
    .meta-col :global(.files) {
      grid-area: auto;
      height: auto !important;
    }
    .diff-col {
      grid-area: 2 / 2 / 4 / 3;
      border-left: 1px solid var(--line);
    }
  }
</style>
