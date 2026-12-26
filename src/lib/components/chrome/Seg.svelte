<script lang="ts" generics="V extends string | number">
  import type { IconName } from "$lib/icons";
  import Icon from "./Icon.svelte";

  interface Option {
    value: V;
    label: string;
    icon?: IconName;
    title?: string;
    disabled?: boolean;
  }

  let {
    label,
    options,
    value,
    size = "tbtn",
    onpick,
  }: {
    /** Names the group for assistive tech. */
    label: string;
    options: readonly Option[];
    /** The picked option; null when none is. */
    value: V | null;
    size?: "tbtn" | "xs" | "sm";
    onpick: (value: V, event: MouseEvent) => void;
  } = $props();
</script>

<div class="seg" role="radiogroup" aria-label={label}>
  {#each options as o (o.value)}
    <button
      type="button"
      class={size}
      class:on={value === o.value}
      role="radio"
      aria-checked={value === o.value}
      disabled={o.disabled}
      title={o.title}
      onclick={(e) => onpick(o.value, e)}
      >{#if o.icon}<Icon name={o.icon} /><span>{o.label}</span>{:else}{o.label}{/if}</button
    >
  {/each}
</div>
