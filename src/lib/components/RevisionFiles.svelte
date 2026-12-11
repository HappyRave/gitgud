<script lang="ts">
  import { untrack } from "svelte";
  import { capFit } from "$lib/capFit";
  import type { FileStat } from "$lib/api";
  import { CHANGE_LETTER } from "$lib/changes";
  import type { PaneList, Row } from "$lib/changes/rows";
  import { markRuns } from "$lib/changes/filter";
  import { blocks, DrawnBlocks } from "$lib/drawnBlocks.svelte";
  import { pathParts } from "$lib/graph/match";
  import ChangeBadge from "./ChangeBadge.svelte";
  import Icon from "./Icon.svelte";

  // The tags beside a file name (+meta, LFS, line endings), fitted to their labels and centred in the row.
  const TAG = 12;
  const TAG_IN = { within: { css: "--row-h", or: 24 } };

  let {
    list,
    stats,
    current,
    picked,
    findQuery,
    words,
    label,
    onfile,
    onfolder,
    onmenu,
    onclearfilter,
  }: {
    list: PaneList;
    stats: ReadonlyMap<string, FileStat>;
    /** The file whose diff shows. */
    current: string | null;
    /** Ctrl / Shift-picked files, when more than one. */
    picked: readonly string[];
    /** The history's find query, marked as the graph marks it. */
    findQuery: string | null;
    /** The filter's words, marked. */
    words: readonly string[];
    label: string;
    onfile: (event: MouseEvent, path: string) => void;
    onfolder: (event: MouseEvent, row: Extract<Row, { kind: "dir" }>) => void;
    onmenu: (event: MouseEvent, path: string) => void;
    onclearfilter: () => void;
  } = $props();

  const BLOCK = 120;
  const rowBlocks = $derived(blocks(list.rows, BLOCK));
  const shown = new DrawnBlocks();
  let el = $state<HTMLUListElement | null>(null);

  $effect(() => {
    if (el) {
      return shown.watch(el);
    }
  });
  $effect(() => {
    const at = current ? list.rows.findIndex((r) => r.kind === "file" && r.item.entry.path === current) : -1;
    if (at >= 0) {
      untrack(() => shown.draw(Math.floor(at / BLOCK)));
    }
  });
</script>

{#snippet stat(added: number, removed: number)}
  {#if added || removed}
    <span class="stat"
      >{#if added}<span class="add">+{added}</span>{/if}{#if added && removed}{" "}{/if}{#if removed}<span class="del">−{removed}</span>{/if}</span
    >
  {/if}
{/snippet}

{#snippet marked(text: string)}{#each markRuns(text, words) as run, i (i)}{#if run.hit}<mark class="f">{run.text}</mark>{:else}{run.text}{/if}{/each}{/snippet}

{#snippet fileRow(row: Extract<Row, { kind: "file" }>)}
  {@const path = row.item.entry.path}
  {@const change = row.item.entry.index}
  {@const s = stats.get(path)}
  {@const multi = picked.length > 1 && picked.includes(path)}
  <li class:nested={row.depth > 0} style:--depth={row.depth} oncontextmenu={(e) => onmenu(e, path)}>
    <button
      class="bare path"
      class:current={path === current}
      class:picked={multi}
      aria-pressed={multi || path === current}
      title={path}
      onmousedown={(e) => e.shiftKey && e.preventDefault()}
      onclick={(e) => onfile(e, path)}
    >
      {#if change}<ChangeBadge letter={CHANGE_LETTER[change]} />{/if}<span class="fp"
        >{#if findQuery}{#each pathParts(row.dir + row.name, findQuery) as part, i (i)}{#if part.mark}<mark class:dir={part.dir}>{part.text}</mark
              >{:else if part.dir}<span class="dir">{part.text}</span>{:else}{part.text}{/if}{/each}{:else}<span class="dir"
            >{@render marked(row.dir)}</span
          >{@render marked(row.name)}{/if}</span
      >
    </button>
    {#if row.item.meta}
      <span class="tag" {@attach capFit(TAG, TAG_IN)} title="{row.item.meta.path} changed too">+meta</span>
    {/if}
    {#if s?.eolOnly}
      <span class="tag eol" {@attach capFit(TAG, TAG_IN)} title="Only line endings changed (CR / LF): nothing you would see">line endings</span>
    {:else if s && !s.binary}
      {@render stat(s.added, s.removed)}
    {/if}
  </li>
{/snippet}

{#snippet dirRow(row: Extract<Row, { kind: "dir" }>)}
  <li class="dirrow" class:nested={row.depth > 0} style:--depth={row.depth}>
    <button
      type="button"
      class="bare fold"
      class:open={row.open}
      aria-expanded={row.open}
      title={row.path}
      onmousedown={(e) => e.shiftKey && e.preventDefault()}
      onclick={(e) => onfolder(e, row)}
      ><span class="chev"><Icon name="chevronRight" size={9} free /></span><Icon name="folder" size={11} /><span class="dname">{row.name}</span></button
    >
    {#if row.hasMeta}
      <span class="tag" {@attach capFit(TAG, TAG_IN)} title="The folder's .meta changed too">+meta</span>
    {/if}
    {#if row.eolOnly}
      <span class="tag eol" {@attach capFit(TAG, TAG_IN)} title="Every file here only changed line endings">line endings</span>
    {/if}
    <span class="dcount">{row.paths.length}</span>
    {@render stat(row.added, row.removed)}
  </li>
{/snippet}

{#if list.total > 0 && list.rows.length === 0}
  <p class="nomatch">No file matches the filter · <button type="button" class="bare link" onclick={onclearfilter}>Clear filter</button></p>
{/if}
<ul class="files" bind:this={el} aria-label={label}>
  {#each rowBlocks as block, b (b)}
    {#if shown.drawn.has(b)}
      {#each block as row (row.kind === "dir" ? row.key : row.item.entry.path)}
        {#if row.kind === "dir"}
          {@render dirRow(row)}
        {:else}
          {@render fileRow(row)}
        {/if}
      {/each}
    {:else}
      <li class="spacer" aria-hidden="true" style:height="calc({block.length} * var(--row-h, 24px))" use:shown.spacer={b}></li>
    {/if}
  {/each}
</ul>

<style>
  .files {
    list-style: none;
    margin: 0;
    padding: 2px 0;
    overflow-y: auto;
    flex: 1;
    min-height: 0;
  }
  li {
    display: flex;
    align-items: center;
    gap: 6px;
    height: var(--row-h, 24px);
    padding: 0 10px 0 calc(10px + var(--depth, 0) * 14px);
    position: relative;
  }
  li.spacer {
    padding: 0;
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
  li:has(.current),
  li:has(.picked) {
    background: var(--sel);
  }
  li:has(.picked.current) {
    box-shadow: inset 2px 0 0 var(--l0);
  }
  .path,
  .fold {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 6px;
    height: 100%;
    padding: 0;
    border: 0;
    border-radius: 0;
    background: transparent;
    font: inherit;
    color: inherit;
    text-align: left;
    white-space: nowrap;
    cursor: default;
  }
  .fold {
    gap: 5px;
  }
  .fold > :global(.icon) {
    color: var(--muted);
  }
  .fp,
  .dname {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .dir {
    color: var(--muted);
  }
  .chev {
    flex: none;
    display: grid;
    place-items: center;
    width: 10px;
    color: var(--muted);
    transition: transform 0.15s;
  }
  .fold.open .chev {
    transform: rotate(90deg);
  }
  .tag {
    flex: none;
    font: 600 9.5px var(--mono);
    padding: 0 4px;
    border-radius: 3px;
    background: var(--hover);
    color: var(--muted);
  }
  .tag.eol {
    font-weight: 500;
    background: var(--warn);
    color: var(--warn-ink);
  }
  .stat,
  .dcount {
    flex: none;
    font: 10.5px var(--mono);
    font-variant-numeric: tabular-nums;
    color: var(--muted);
  }
  .stat .add {
    color: var(--add-ink);
  }
  .stat .del {
    color: var(--bad-ink);
  }
  /* The history's find match, as the graph marks it. */
  mark {
    color: inherit;
    background: color-mix(in srgb, var(--l4) 26%, transparent);
    box-shadow: 0 0 0 1px color-mix(in srgb, var(--l4) 45%, transparent);
    border-radius: 2px;
  }
  /* The filter's words, as the working copy marks them. */
  mark.f {
    background: color-mix(in srgb, var(--l0) 22%, transparent);
    box-shadow: none;
  }
  .nomatch {
    flex: none;
    margin: 6px 10px;
    color: var(--muted);
    font-size: 11.5px;
    white-space: nowrap;
  }
  .link {
    display: inline;
    padding: 0;
    color: var(--l0);
    font: inherit;
  }
  @media (prefers-reduced-motion: reduce) {
    .chev {
      transition: none;
    }
  }
</style>
