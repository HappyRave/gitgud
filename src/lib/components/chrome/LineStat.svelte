<script lang="ts">
  /** A row's "+12 −3"; nothing when no line changed. */
  let { added, removed }: { added: number; removed: number } = $props();
</script>

{#if added || removed}
  <span class="stat"
    >{#if added}<span class="add">+{added}</span>{/if}{#if added && removed}{" "}{/if}{#if removed}<span class="del">−{removed}</span>{/if}</span
  >
{/if}

<style>
  .stat {
    flex: none;
    font: 10.5px var(--mono);
    font-variant-numeric: tabular-nums;
  }
  .add {
    color: var(--add-ink);
  }
  .del {
    color: var(--bad-ink);
  }
</style>
