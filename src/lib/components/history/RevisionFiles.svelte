<script lang="ts">
  import type { FileStat } from "$lib/api";
  import { CHANGE_LETTER } from "$lib/changes/rows";
  import type { PaneList, Row } from "$lib/changes/rows";
  import ChangeBadge from "$lib/components/chrome/ChangeBadge.svelte";
  import FolderRow from "$lib/components/chrome/FolderRow.svelte";
  import LineStat from "$lib/components/chrome/LineStat.svelte";
  import RowList from "$lib/components/chrome/RowList.svelte";
  import RowPath from "$lib/components/chrome/RowPath.svelte";
  import RowTag from "$lib/components/chrome/RowTag.svelte";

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
</script>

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
      aria-label={change ? `${path}, ${change}` : path}
      title={path}
      onmousedown={(e) => e.shiftKey && e.preventDefault()}
      onclick={(e) => onfile(e, path)}
    >
      {#if change}<ChangeBadge letter={CHANGE_LETTER[change]} />{/if}<RowPath dir={row.dir} name={row.name} {words} {findQuery} />
    </button>
    {#if row.item.meta}
      <RowTag text="+meta" title="{row.item.meta.path} changed too" />
    {/if}
    {#if s?.eolOnly}
      <RowTag text="line endings" title="Only line endings changed (CR / LF): nothing you would see" warn />
    {:else if s && !s.binary}
      <LineStat added={s.added} removed={s.removed} />
    {/if}
  </li>
{/snippet}

{#snippet dirRow(row: Extract<Row, { kind: "dir" }>)}
  <li class="dirrow" class:nested={row.depth > 0} style:--depth={row.depth}>
    <FolderRow {row} onclick={(e) => onfolder(e, row)} />
  </li>
{/snippet}

{#if list.total > 0 && list.rows.length === 0}
  <p class="nomatch">No file matches the filter · <button type="button" class="bare link" onclick={onclearfilter}>Clear filter</button></p>
{/if}
<RowList rows={list.rows} {label} {current}>
  {#snippet row(row)}
    {#if row.kind === "dir"}
      {@render dirRow(row)}
    {:else}
      {@render fileRow(row)}
    {/if}
  {/snippet}
</RowList>

<style>
  li:has(.current),
  li:has(.picked) {
    background: var(--sel);
  }
  li:has(.picked.current) {
    box-shadow: inset 2px 0 0 var(--l0);
  }
  .path {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 6px;
    height: 100%;
    text-align: left;
    white-space: nowrap;
  }
  .nomatch {
    flex: none;
    margin: 6px 10px;
    color: var(--muted);
    font-size: 11.5px;
    white-space: nowrap;
  }
</style>
