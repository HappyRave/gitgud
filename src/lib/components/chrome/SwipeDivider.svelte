<script lang="ts">
  import { swipeDrag } from "$lib/viewers/compare";
  import Icon from "./Icon.svelte";

  let {
    value,
    onchange,
    host,
    margin,
    inset = 0,
    interactive = true,
    lineClass = "",
  }: {
    value: number;
    onchange?: (value: number) => void;
    host?: () => HTMLElement | null | undefined;
    margin?: number;
    inset?: number;
    interactive?: boolean;
    lineClass?: string;
  } = $props();

  const left = $derived(inset > 0 ? `calc(${inset}px + ${value} * (100% - ${inset * 2}px))` : `${value * 100}%`);
</script>

<div class="swipe-line {lineClass}" style:left>
  {#if interactive && onchange}
    <button type="button" class="handle" aria-label="Drag to swipe" use:swipeDrag={{ host, set: onchange, value, margin }}><Icon name="swipe" /></button>
  {/if}
</div>
