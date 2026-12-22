<script lang="ts" generics="M extends string">
  let {
    mode = $bindable(),
    onion = $bindable(),
    enabled,
    modes,
    onionLabel,
    onionName = "Onion opacity",
    onionMin = 0,
    onionMax = 1,
  }: {
    mode: M;
    onion: number;
    /** Off while only one version is shown. */
    enabled: boolean;
    modes: [M, string][];
    onionLabel: string;
    onionName?: string;
    onionMin?: number;
    onionMax?: number;
  } = $props();
</script>

<div class="seg" role="radiogroup" aria-label="Compare mode">
  {#each modes as [m, label] (m)}
    <button
      type="button"
      class="tbtn"
      class:on={enabled && mode === m}
      role="radio"
      aria-checked={enabled && mode === m}
      disabled={!enabled}
      onclick={() => (mode = m)}>{label}</button
    >
  {/each}
</div>
{#if enabled && mode === "onion"}
  <label class="onion"
    >{onionLabel}
    <input type="range" min={onionMin} max={onionMax} step="0.05" bind:value={onion} aria-label={onionName} /></label
  >
{/if}

<style>
  .onion {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font: 10.5px var(--mono);
    color: var(--muted);
  }
  .onion input {
    width: 90px;
  }
</style>
