<script lang="ts">
  import { swipeDrag } from "$lib/viewers/compare";
  import Icon from "./Icon.svelte";

  let {
    value,
    onchange,
    host,
    margin,
    inset = 0,
  }: {
    value: number;
    /** Without it the line has no handle. */
    onchange?: (value: number) => void;
    host?: () => HTMLElement | null | undefined;
    margin?: number;
    inset?: number;
  } = $props();

  const left = $derived(inset > 0 ? `calc(${inset}px + ${value} * (100% - ${inset * 2}px))` : `${value * 100}%`);
</script>

<div class="swipe-line" style:left>
  {#if onchange}
    <button type="button" class="handle" aria-label="Drag to swipe" use:swipeDrag={{ host, set: onchange, value, margin }}><Icon name="swipe" /></button>
  {/if}
</div>
