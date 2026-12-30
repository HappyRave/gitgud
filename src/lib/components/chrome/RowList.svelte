<script lang="ts">
  import { type Snippet, untrack } from "svelte";
  import type { Row } from "$lib/changes/rows";
  import { blocks, DrawnBlocks } from "$lib/drawnBlocks.svelte";

  let {
    rows,
    label,
    current,
    scroller,
    row,
  }: {
    rows: readonly Row[];
    label: string;
    /** The shown file, drawn wherever it is in the list. */
    current: string | null;
    /** What the list scrolls in; the list itself by default. */
    scroller?: HTMLElement | null;
    /** One row's `<li>`. */
    row: Snippet<[Row]>;
  } = $props();

  const BLOCK = 120;
  const rowBlocks = $derived(blocks(rows, BLOCK));
  const shown = new DrawnBlocks();
  let el = $state<HTMLUListElement | null>(null);
  const view = $derived(scroller === undefined ? el : scroller);

  $effect(() => {
    if (view) {
      return shown.watch(view);
    }
  });
  $effect(() => {
    const count = rowBlocks.length;
    const at = current ? rows.findIndex((r) => r.kind === "file" && r.item.entry.path === current) : -1;
    untrack(() => {
      shown.trim(count);
      shown.draw(Math.floor(at / BLOCK));
    });
  });
</script>

<ul class="file-rows" class:scrolls={scroller === undefined} bind:this={el} aria-label={label}>
  {#each rowBlocks as block, b (b)}
    {#if shown.drawn.has(b)}
      {#each block as r (r.kind === "dir" ? r.key : r.item.entry.path)}
        {@render row(r)}
      {/each}
    {:else}
      <li aria-hidden="true" style:height="calc({block.length} * var(--row-h, 24px))" use:shown.spacer={b}></li>
    {/if}
  {/each}
</ul>

<style>
  ul {
    list-style: none;
    margin: 0;
    padding: 2px 0;
  }
  .scrolls {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
  }
  /* Weak enough that the list's owner restyles a row with a plain `li`. */
  :global {
    :where(.file-rows) > li {
      display: flex;
      align-items: center;
      gap: 6px;
      height: var(--row-h, 24px);
      padding: 0 10px 0 calc(10px + var(--depth, 0) * 14px);
      position: relative;
    }
    :where(.file-rows) > li:hover {
      background: var(--hover);
    }
    /* A guide line under each open folder's chevron. */
    :where(.file-rows) > li.nested::before {
      content: "";
      position: absolute;
      top: 0;
      bottom: 0;
      left: 15px;
      width: calc(var(--depth) * 14px - 5px);
      background: linear-gradient(to right, var(--line) 1px, transparent 1px) 0 0 / 14px 100% repeat-x;
      pointer-events: none;
    }
  }
</style>
