<script lang="ts">
  import type { CompositionShare } from "$lib/api";
  import { languageSlices } from "$lib/composition/shares";

  let { code, text }: { code: CompositionShare[]; text: boolean } = $props();

  const slices = $derived(languageSlices(code));
</script>

{#if slices.length}
  <span class="bar" aria-hidden="true">
    {#each slices as s (s.name)}<i style:flex="{s.percent} 0 0" style:background={s.color}></i>{/each}
  </span>
  {#if text}
    <span class="top">{slices[0].name} <span class="n">{Math.round(slices[0].percent)}%</span></span>
  {/if}
{/if}

<style>
  .bar {
    display: flex;
    flex: none;
    gap: 1.5px;
    width: 52px;
    height: 6px;
    border-radius: 3px;
    overflow: hidden;
  }
  .top {
    white-space: nowrap;
  }
  .n {
    font: 11.5px var(--mono);
    color: var(--fg);
    font-variant-numeric: tabular-nums;
  }
</style>
