<script lang="ts">
  import type { Level, Pack } from "$lib/api";
  import { formatBytes } from "$lib/text";
  import { LEVELS, LEVEL_LABEL, levelHint, packName } from "$lib/lfs/partial";
  import Seg from "$lib/components/chrome/Seg.svelte";

  let {
    pack,
    disabled,
    cancelling,
    workingHere,
    onselect,
    oncancel,
  }: {
    pack: Pack;
    disabled: boolean;
    cancelling: boolean;
    workingHere: boolean;
    onselect: (level: Level) => void;
    oncancel: () => void;
  } = $props();
</script>

<div class="acts">
  <Seg
    label="How much of {packName(pack)} to download"
    size="sm"
    options={LEVELS.map((value) => ({ value, label: LEVEL_LABEL[value], disabled }))}
    value={pack.level}
    onpick={(level, e) => {
      e.stopPropagation();
      onselect(level);
    }}
  />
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
  {:else}
    <span class="hint">{levelHint(pack, formatBytes)}</span>
  {/if}
</div>

<style>
  .acts {
    display: flex;
    gap: 8px;
    align-items: center;
  }
  .hint {
    margin-left: auto;
    font-size: 11px;
    color: var(--muted);
    white-space: nowrap;
  }
  .acts > .sm {
    margin-left: auto;
  }
</style>
