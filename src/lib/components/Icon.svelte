<script lang="ts">
  import { ICONS, type IconName } from "$lib/icons";

  let { name, size }: { name: IconName; size?: number } = $props();

  const def = $derived(ICONS[name]);
  const box = $derived(size ?? def.box);
</script>

<span class="icon" style:width="{box}px" style:height="{box}px" style:--icon-s="{box}px" aria-hidden="true">
  <svg width={box} height={box} viewBox="0 0 {def.box} {def.box}">
    {#each def.parts as part, i (i)}
      {@const ink = part.tone ? "var(--icon-on)" : "currentColor"}
      {#if part.fill}
        <path d={part.d} fill={ink} fill-rule={part.evenodd ? "evenodd" : undefined} />
      {:else}
        <path d={part.d} fill="none" stroke={ink} stroke-width="1" stroke-linecap="round" stroke-linejoin="round" />
      {/if}
    {/each}
  </svg>
</span>

<style>
  .icon {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex: none;
    vertical-align: calc(0.5cap - var(--icon-s) / 2);
  }
  svg {
    display: block;
  }
</style>
