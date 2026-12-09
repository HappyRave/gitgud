<script lang="ts">
  import { tick, untrack, type Snippet } from "svelte";
  import type { CommitDetail, FileDiff, UnityYamlDiff } from "$lib/api";
  import { CHANGE_LETTER } from "$lib/changes";
  import { pathParts } from "$lib/graph/match";
  import { launchItems } from "$lib/launch";
  import type { ModelSide } from "$lib/model/open";
  import { clampList, commitListsHeight, SPLIT_PX } from "$lib/inspector";
  import { blocks, DrawnBlocks } from "$lib/drawnBlocks.svelte";
  import { prefs, setPaneSize, toggleIgnoreWhitespace } from "$lib/prefs.svelte";
  import ChangeBadge from "./ChangeBadge.svelte";
  import ContextMenu, { type MenuItem } from "./ContextMenu.svelte";
  import type { PickedFile } from "$lib/compare/files";
  import { canCompare } from "$lib/viewers/route";
  import { applyFileClick, pickedPaths, singleFileSelection, type FileSelection } from "$lib/working";
  import FileCompare from "./FileCompare.svelte";
  import FileDiffPane from "./FileDiffPane.svelte";
  import Splitter from "./Splitter.svelte";
  import Icon from "./Icon.svelte";
  import ViewSwitch from "./ViewSwitch.svelte";

  let {
    repoId,
    kind,
    tag,
    revision,
    load,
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
    loadDiff: (path: string, ignoreWs: boolean) => Promise<FileDiff>;
    loadUnity?: (path: string) => Promise<UnityYamlDiff>;
    /** A file's two versions, for the visual viewers and image diffs. */
    versions: (detail: CommitDetail) => { before: ModelSide | null; after: ModelSide };
    filesLabel: string;
    /** The work tree, for the file rows' Explorer / terminal / editor menu. */
    root?: string | null;
    onlaunchfail?: (message: string) => void;
    onhistory?: (path: string) => void;
    onblame?: (path: string, rev: string) => void;
    onclose: () => void;
    /** The revision's own card: message and people, or a stash's actions. */
    card: Snippet<[CommitDetail]>;
    /** One row of buttons under the diff. */
    actions?: Snippet<[CommitDetail]>;
  } = $props();

  let detail = $state.raw<CommitDetail | null>(null);
  let file = $state<string | null>(null);
  let error = $state<string | null>(null);
  const FILES_BLOCK = 120;
  const fileBlocks = $derived(detail ? blocks(detail.files, FILES_BLOCK) : []);
  const filesShown = new DrawnBlocks();
  let filesEl = $state<HTMLUListElement | null>(null);

  $effect(() => {
    void detail;
    untrack(() => filesShown.reset());
  });
  $effect(() => {
    if (filesEl) {
      return filesShown.watch(filesEl);
    }
  });
  $effect(() => {
    const f = file;
    const files = detail?.files;
    if (!f || !files) {
      return;
    }
    const at = files.findIndex((x) => x.path === f);
    if (at >= 0) {
      untrack(() => filesShown.draw(Math.floor(at / FILES_BLOCK)));
    }
  });

  $effect(() => {
    void revision;
    detail = null;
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
          file = (match ?? d.files[0])?.path ?? null;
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
    return () => {
      stale = true;
    };
  });

  const sides = $derived(detail ? versions(detail) : null);

  /** Ctrl / Shift-click picks several files, as in the working copy (one list, so one side). */
  let picks = $state.raw<FileSelection>(singleFileSelection(null));
  const picked = $derived(pickedPaths(picks.keys, "unstaged"));
  let comparing = $state.raw<PickedFile[] | null>(null);

  function clickFile(event: MouseEvent, path: string) {
    const ctrl = event.ctrlKey || event.metaKey;
    const shift = event.shiftKey;
    const order = (detail?.files ?? []).map((f) => ({ path: f.path, side: "unstaged" as const }));
    const current = picks.keys.size || !file ? picks : singleFileSelection({ path: file, side: "unstaged" });
    picks = applyFileClick(order, current, { path, side: "unstaged" }, { ctrl, shift });
    file = picks.active?.path ?? file;
    if (picks.keys.size < 2) {
      comparing = null;
    }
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
    const items: MenuItem[] = compareItems(path);
    if (onhistory) {
      items.push({ label: "History", run: () => onhistory(path) });
    }
    if (onblame && detail) {
      const rev = detail.id;
      items.push({ label: "Blame", run: () => onblame(path, rev) });
    }
    if (root) {
      const fail = (m: string) => (onlaunchfail ? onlaunchfail(m) : console.error(m));
      items.push(...launchItems(root, path, fail));
    }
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

<section class="detail insp-wide" bind:this={detailEl} aria-label={kind}>
  <div class="ph">
    {kind} <span class="ct">· {tag}</span>
    <span class="r">
      {#if file}
        <ViewSwitch path={file} />
      {/if}
      {#if file && onhistory}
        <button type="button" class="close" title="File history" onclick={() => file && onhistory(file)}>History</button>
      {/if}
      {#if file && onblame && detail}
        {@const rev = detail.id}
        <button type="button" class="close" title="Annotate file at this {kind.toLowerCase()}" onclick={() => file && onblame(file, rev)}>Blame</button>
      {/if}
      <button
        type="button"
        class="close"
        class:on={prefs.ignoreWhitespace}
        aria-pressed={prefs.ignoreWhitespace}
        title="Ignore whitespace changes"
        onclick={toggleIgnoreWhitespace}>±ws</button
      >
      <button class="close" onclick={onclose} aria-label="Back to working copy" title="Esc in the graph"><Icon name="close" /> Close</button>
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

      <div class="grp">{detail.files.length} {detail.files.length === 1 ? "file" : "files"}</div>
      <ul class="files" bind:this={filesEl} aria-label={filesLabel}>
        {#each fileBlocks as block, b (b)}
          {#if filesShown.drawn.has(b)}
            {#each block as f (f.path)}
              {@const multi = picked.length > 1 && picked.includes(f.path)}
              <li oncontextmenu={(e) => openFileMenu(e, f.path)}>
                <button
                  class="bare"
                  class:current={f.path === file}
                  class:picked={multi}
                  aria-pressed={multi || f.path === file}
                  title={f.path}
                  onmousedown={(e) => e.shiftKey && e.preventDefault()}
                  onclick={(e) => clickFile(e, f.path)}>
                  <ChangeBadge letter={CHANGE_LETTER[f.change]} /><span class="fp"
                    >{#each pathParts(f.path, findQuery) as part, i (i)}{#if part.mark}<mark class:dir={part.dir}>{part.text}</mark>{:else if part.dir}<span
                          class="dir">{part.text}</span
                        >{:else}{part.text}{/if}{/each}</span
                  >
                </button>
              </li>
            {/each}
          {:else}
            <li class="spacer" aria-hidden="true" style:height="calc({block.length} * var(--row-h, 24px))" use:filesShown.spacer={b}></li>
          {/if}
        {/each}
      </ul>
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
        <FileDiffPane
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
  .diff-col > :global(*) {
    flex: 1;
    min-height: 0;
  }
  .close {
    height: 20px;
    padding: 0 7px;
    font-size: 11px;
  }
  .pad,
  .note {
    padding: 0 10px;
    color: var(--muted);
  }
  .files {
    list-style: none;
    margin: 0;
    padding: 2px 0;
    overflow-y: auto;
    flex: 1;
    min-height: 0;
  }
  .files button {
    border: 0;
    background: transparent;
    font: inherit;
    color: inherit;
    border-radius: 0;
    box-sizing: border-box;
    display: flex;
    align-items: center;
    gap: 6px;
    width: 100%;
    height: var(--row-h, 24px);
    padding: 0 10px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    cursor: default;
  }
  .files button:hover {
    background: var(--hover);
  }
  .files button.current,
  .files button.picked {
    background: var(--sel);
  }
  .files button.picked.current {
    box-shadow: inset 2px 0 0 var(--l0);
  }
  .fp {
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .dir {
    color: var(--muted);
  }
  /* The history's find match, as the graph marks it. */
  mark {
    color: inherit;
    background: color-mix(in srgb, var(--l4) 26%, transparent);
    box-shadow: 0 0 0 1px color-mix(in srgb, var(--l4) 45%, transparent);
    border-radius: 2px;
  }
  @media (min-width: 2400px) {
    .acts {
      grid-area: 3 / 1;
    }
    :global(.cd-split) {
      display: none;
    }
    .meta-col .files {
      grid-area: auto;
      height: auto !important;
    }
    .diff-col {
      grid-area: 2 / 2 / 4 / 3;
      border-left: 1px solid var(--line);
    }
  }
</style>
