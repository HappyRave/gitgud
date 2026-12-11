<script lang="ts">
  import { fitIcon, strokeFor } from "$lib/iconFit";
  import { dropToBaseline, fitForText } from "$lib/iconPlace";
  import { ICONS, type IconName } from "$lib/icons";
  import { screenScale } from "$lib/screenScale.svelte";
  import { textLine, type TextLine } from "$lib/textLine";

  // `free`: drawn in its own square, ink centred, for an icon that turns (a fold's chevron). Otherwise
  // the icon sits on the line of its parent's text, its ink centred on the capitals.
  let { name, size, free = false }: { name: IconName; size?: number; free?: boolean } = $props();

  const def = $derived(ICONS[name]);
  const box = $derived(size ?? def.box);
  // Device pixels per icon unit.
  const scale = $derived((screenScale.value * box) / def.box);
  let line = $state<TextLine | null>(null);

  const drawn = $derived.by(() => {
    const s = screenScale.value;
    if (free) {
      const icon = fitIcon(def, { scale, stroke: strokeFor(scale), parity: 1 });
      return { icon, left: (box - icon.w / s) / 2, top: (box - icon.h / s) / 2 };
    }
    if (!line) {
      return null;
    }
    const placed = fitForText(name, def, scale, line.capRows);
    return { icon: placed.icon, left: (box - placed.icon.w / s) / 2, top: line.baseline - dropToBaseline(placed, line.capMid) / s };
  });

  function measure(node: HTMLElement) {
    if (free) {
      return;
    }
    if (!node.parentElement) {
      throw new Error(`Icon "${name}": no parent to sit on`);
    }
    line = textLine(node.parentElement, screenScale.value);
  }
</script>

<span class="icon" class:free style:width="{box}px" style:height="{free ? box : line?.height}px" aria-hidden="true" {@attach measure}>
  {#if drawn}
    {@const s = screenScale.value}
    <svg width={drawn.icon.w / s} height={drawn.icon.h / s} viewBox="0 0 {drawn.icon.w} {drawn.icon.h}" style:left="{drawn.left}px" style:top="{drawn.top}px">
      {#each drawn.icon.parts as part, i (i)}
        <path d={part.d} fill={part.tone ? "var(--icon-on)" : "currentColor"} fill-rule={part.evenodd ? "evenodd" : undefined} />
      {/each}
    </svg>
  {/if}
</span>

<style>
  /* As tall as the parent's line box and aligned like its text, so the drawing is placed from the
     text's baseline whatever lays the row out (flex, grid or a line of text). */
  .icon {
    position: relative;
    display: inline-block;
    flex: none;
    vertical-align: top;
  }
  .icon.free {
    vertical-align: middle;
  }
  svg {
    position: absolute;
    display: block;
  }
</style>
