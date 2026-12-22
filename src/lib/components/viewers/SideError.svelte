<script lang="ts">
  import type { BinarySide } from "$lib/api";
  import type { Failure } from "$lib/failure";
  import { type FetchLfs, type FetchSide, SideFetches } from "$lib/lfs/fetch.svelte";
  import FetchLfsButton from "$lib/components/lfs/FetchLfsButton.svelte";

  let {
    label,
    error,
    which = "before",
    meta = null,
    onfetch,
  }: {
    label: string;
    error: Failure | string;
    which?: FetchSide;
    meta?: BinarySide | null;
    onfetch?: FetchLfs;
  } = $props();

  const fetches = new SideFetches();
  const missing = $derived(meta?.lfs !== false && typeof error !== "string" && error.kind === "notDownloaded");
</script>

<div class="gate" role="alert">
  <span><b>{label}</b> can't load: {error}</span>
  {#if missing && onfetch}
    <FetchLfsButton {fetches} side={which} size={meta?.size} fetch={() => onfetch(which, meta)} />
  {/if}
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
</style>
