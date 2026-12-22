<script lang="ts" generics="S extends string">
  import type { SideFetches } from "$lib/lfs/fetch.svelte";
  import { formatBytes } from "$lib/text";

  let {
    fetches,
    side,
    size = null,
    disabled = false,
    fetch,
  }: {
    /** The view's fetches: this button starts and follows its `side`'s. */
    fetches: SideFetches<S>;
    side: S;
    /** The object's size; null when the view couldn't tell. */
    size?: number | null;
    disabled?: boolean;
    fetch: () => Promise<void>;
  } = $props();
</script>

<button type="button" class="fetchbtn" disabled={disabled || fetches.running[side]} onclick={() => fetches.run(side, fetch)}>
  {fetches.running[side] ? "Fetching…" : `Fetch LFS object${size === null ? "" : ` (${formatBytes(size)})`}`}
</button>
{#if fetches.error[side]}
  <span class="ferr" role="alert">{fetches.error[side]}</span>
{/if}

<style>
  .ferr {
    color: var(--bad-ink);
    font-size: 11px;
  }
</style>
