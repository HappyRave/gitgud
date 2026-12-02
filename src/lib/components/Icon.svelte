<script lang="ts">
  import { ICONS, type IconName } from "$lib/icons";

  let { name, size }: { name: IconName; size?: number } = $props();

  const icon = $derived(ICONS[name]);
  const px = $derived(size ?? icon.box);
</script>

<svg
  class="icon"
  width={px}
  height={px}
  viewBox="0 0 {icon.box} {icon.box}"
  aria-hidden="true"
  stroke-linecap="round"
  stroke-linejoin="round"
>
  {#each icon.parts as part, i (i)}
    <path
      d={part.d}
      fill={part.fill ? "currentColor" : "none"}
      stroke={part.fill ? "none" : "currentColor"}
      fill-rule={part.evenodd ? "evenodd" : undefined}
    />
  {/each}
</svg>

<style>
  .icon {
    display: inline-block;
    flex: none;
    vertical-align: -1.5px;
  }
</style>
