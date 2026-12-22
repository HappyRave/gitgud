<script lang="ts">
  import type { BinarySide } from "$lib/api";
  import type { Failure } from "$lib/failure";
  import { SideFetches } from "$lib/lfsFetch.svelte";
  import { formatBytes } from "$lib/text";

  let {
    label,
    error,
    which = "before",
    meta = null,
    onfetch,
  }: {
    label: string;
    error: Failure | string;
    which?: "before" | "after";
    meta?: BinarySide | null;
    onfetch?: (side: "before" | "after", meta: BinarySide) => Promise<void>;
  } = $props();

  const fetches = new SideFetches();
  const missing = $derived(!!meta?.lfs && typeof error !== "string" && error.kind === "notDownloaded");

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
      {fetches.running[which] ? "Fetching…" : `Fetch LFS object (${formatBytes(meta.size)})`}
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
  .ferr {
    color: var(--bad-ink);
    font-size: 11px;
  }
</style>
