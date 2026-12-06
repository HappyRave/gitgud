<script lang="ts">
  import type { Level, LfsPlan, Pack } from "$lib/api";
  import { formatBytes } from "$lib/text";
  import { LEVELS, LEVEL_LABEL, levelHint, packName } from "$lib/lfs/partial";

  let {
    pack,
    index,
    plan,
    disabled,
    cancelling,
    workingHere,
    onselect,
    oncancel,
  }: {
    pack: Pack;
    index: number;
    plan: LfsPlan | null;
    disabled: boolean;
    cancelling: boolean;
    workingHere: boolean;
    onselect: (level: Level) => void;
    oncancel: () => void;
  } = $props();
</script>

<div class="acts">
  <span class="seg" role="radiogroup" aria-label="How much of {packName(pack)} to download">
    {#each LEVELS as level (level)}
      <button
        type="button"
        class="tbtn"
        role="radio"
        aria-checked={pack.level === level}
        class:on={pack.level === level}
        {disabled}
        onclick={(e) => {
          e.stopPropagation();
          onselect(level);
        }}>{LEVEL_LABEL[level]}</button
      >
    {/each}
  </span>
  {#if workingHere}
    <button
      type="button"
      class="sm"
      disabled={cancelling}
      onclick={(e) => {
        e.stopPropagation();
        oncancel();
      }}>{cancelling ? "Cancelling…" : "Cancel"}</button
    >
  {:else if plan}
    <span class="hint">{levelHint(plan, index, formatBytes)}</span>
  {/if}
</div>

<style>
  .acts {
    display: flex;
    gap: 8px;
    align-items: center;
  }
  .seg .tbtn {
    height: 22px;
    padding: 0 9px;
    font-size: 11.5px;
  }
  .hint {
    margin-left: auto;
    font-size: 11px;
    color: var(--muted);
    white-space: nowrap;
  }
  .acts .sm {
    margin-left: auto;
  }
</style>
