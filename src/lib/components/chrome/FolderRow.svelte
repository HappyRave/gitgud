<script lang="ts">
  import type { Row } from "$lib/changes/rows";
  import Icon from "./Icon.svelte";
  import LineStat from "./LineStat.svelte";
  import RowTag from "./RowTag.svelte";

  /** A folder's line in a file tree: fold button, tags, file count, +/−. The `<li>` is the list's. */
  let { row, onclick }: { row: Extract<Row, { kind: "dir" }>; onclick: (event: MouseEvent) => void } = $props();
</script>

<button
  type="button"
  class="bare fold"
  class:open={row.open}
  aria-expanded={row.open}
  title={row.path}
  onmousedown={(e) => e.shiftKey && e.preventDefault()}
  {onclick}
  ><span class="chev"><Icon name="chevronRight" size={9} /></span><Icon name="folder" size={11} /><span class="dname">{row.name}</span></button
>
{#if row.hasMeta}
  <RowTag text="+meta" title="The folder's .meta changed too" />
{/if}
{#if row.eolOnly}
  <RowTag text="line endings" title="Every file here only changed line endings" warn />
{/if}
<span class="dcount">{row.paths.length}</span>
<LineStat added={row.added} removed={row.removed} />

<style>
  .fold {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 5px;
    padding: 0;
    height: 100%;
    border: 0;
    border-radius: 0;
    background: transparent;
    font: inherit;
    color: inherit;
    text-align: left;
    white-space: nowrap;
    cursor: default;
  }
  .fold > :global(.icon) {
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
  .dname {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    padding-block: 4px;
    margin-block: -4px;
  }
  .dcount {
    flex: none;
    font: 10.5px var(--mono);
    font-variant-numeric: tabular-nums;
    color: var(--muted);
  }
  @media (prefers-reduced-motion: reduce) {
    .chev {
      transition: none;
    }
  }
</style>
