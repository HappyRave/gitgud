<script lang="ts">
  import { untrack, type Snippet } from "svelte";
  import type { CommitDetail, FileDiff, UnityYamlDiff } from "$lib/api";
  import { CHANGE_LETTER } from "$lib/changes";
  import { launchItems } from "$lib/launch";
  import type { ModelSide } from "$lib/model/open";
  import { clampList, listsHeight, SPLIT_PX, stagedHeight } from "$lib/inspector";
  import { prefs, setPaneSize, toggleIgnoreWhitespace } from "$lib/prefs.svelte";
  import ChangeBadge from "./ChangeBadge.svelte";
  import ContextMenu, { type MenuItem } from "./ContextMenu.svelte";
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
  }: {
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

  $effect(() => {
    void revision;
    detail = null;
    file = null;
    error = null;
    let stale = false;
    untrack(load).then(
      (d) => {
        if (!stale) {
          detail = d;
          file = d.files[0]?.path ?? null;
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

  let fileMenu = $state<{ x: number; y: number; items: MenuItem[] } | null>(null);

  function openFileMenu(event: MouseEvent, path: string) {
    if (!root) {
      return;
    }
    event.preventDefault();
    const fail = (m: string) => (onlaunchfail ? onlaunchfail(m) : console.error(m));
    fileMenu = { x: event.clientX, y: event.clientY, items: launchItems(root, path, fail) };
  }

  let detailEl = $state<HTMLElement | null>(null);
  let dragStart = 0;

  /** Dragging resizes the working copy's lower pane (Changes), so both views keep their diff at the same height. */
  function resizeLists(h: number) {
    const changes = h - stagedHeight() - SPLIT_PX;
    const rest = 28 + stagedHeight() + 2 * SPLIT_PX + 140 + 26 + 106;
    setPaneSize("workingChangesHeight", clampList(changes, detailEl?.clientHeight || 800, rest));
  }
</script>

<section class="detail" bind:this={detailEl} aria-label={kind}>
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
    <div class="meta-col" style:--h="{listsHeight()}px">
      <div class="card">
        <div class="cbd">{@render card(detail)}</div>
      </div>

      <div class="grp">{detail.files.length} {detail.files.length === 1 ? "file" : "files"}</div>
      <ul class="files" aria-label={filesLabel}>
        {#each detail.files as f (f.path)}
          {@const cut = f.path.lastIndexOf("/") + 1}
          <li oncontextmenu={(e) => openFileMenu(e, f.path)}>
            <button class="bare" class:current={f.path === file} aria-pressed={f.path === file} title={f.path} onclick={() => (file = f.path)}>
              <ChangeBadge letter={CHANGE_LETTER[f.change]} /><span class="fp"><span class="dir">{f.path.slice(0, cut)}</span>{f.path.slice(cut)}</span>
            </button>
          </li>
        {/each}
      </ul>
    </div>

    <Splitter
      orientation="horizontal"
      label="Resize changed files list"
      class="cd-split"
      onstart={() => (dragStart = listsHeight())}
      ondrag={(d) => resizeLists(dragStart + d)}
      onstep={(d) => resizeLists(listsHeight() + d)}
      onreset={() => setPaneSize("workingChangesHeight", null)}
    />

    <div class="diff-col">
      {#if file && sides}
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
  /* As tall as the working copy's two lists, so the diff starts where it does there. */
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
    all: unset;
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
  .files button.current {
    background: var(--sel);
  }
  .files button:focus-visible {
    outline: 2px solid var(--l0);
    outline-offset: -2px;
  }
  .fp {
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .dir {
    color: var(--muted);
  }
  @media (min-width: 2400px) {
    .detail {
      display: grid;
      grid-template-columns: minmax(320px, 2fr) 3fr;
      grid-template-rows: auto minmax(0, 1fr) auto;
    }
    .acts {
      grid-area: 3 / 1;
    }
    :global(.cd-split) {
      display: none;
    }
    .ph {
      grid-column: 1 / -1;
    }
    .meta-col {
      grid-area: 2 / 1;
      overflow-y: auto;
    }
    .meta-col .files {
      grid-area: auto;
      height: auto !important;
      max-height: none;
      flex: 1;
      border-bottom: 0;
    }
    .diff-col {
      grid-area: 2 / 2 / 4 / 3;
      border-left: 1px solid var(--line);
    }
  }
</style>
