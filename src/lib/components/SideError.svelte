<script lang="ts">
  import type { BinarySide } from "$lib/api";
  import { SideFetches } from "$lib/lfsFetch.svelte";
  import { formatSize } from "$lib/merge/resolve";

  let {
    label,
    error,
    which = "before",
    meta = null,
    onfetch,
  }: {
    label: string;
    error: string;
    which?: "before" | "after";
    meta?: BinarySide | null;
    onfetch?: (side: "before" | "after", meta: BinarySide) => Promise<void>;
  } = $props();

  const fetches = new SideFetches();
  const missing = $derived(!!meta?.lfs && /isn't downloaded/.test(error));

  function run() {
    const fetch = onfetch;
    const m = meta;
    if (fetch && m) {
      fetches.run(which, () => fetch(which, m));
    }
  }
</script>

<div class="gate" role="alert">
  <span><b>{label}</b> can't load: {error}</span>
  {#if missing && onfetch && meta}
    <button type="button" class="fetchbtn" disabled={fetches.running[which]} onclick={run}>
      {fetches.running[which] ? "Fetching…" : `Fetch LFS object (${formatSize(meta.size)})`}
    </button>
  {/if}
  {#if fetches.error[which]}<span class="ferr">{fetches.error[which]}</span>{/if}
</div>

<style>
  .gate {
    display: grid;
    gap: 6px;
    justify-items: center;
    padding: 14px 10px;
    text-align: center;
    color: var(--muted);
    font-size: 11.5px;
  }
  .fetchbtn {
    height: 24px;
    padding: 0 9px;
    font-size: 11.5px;
  }
  .ferr {
    color: var(--bad-ink);
    font-size: 11px;
  }
</style>
