<script lang="ts">
  import type { BinaryMeta } from "$lib/api";
  import type { Failure } from "$lib/failure";
  import type { FetchLfs } from "$lib/lfsFetch.svelte";
  import LfsBinaryCard from "$lib/components/lfs/LfsBinaryCard.svelte";
  import SideError from "$lib/components/merge/SideError.svelte";

  let {
    message,
    className = "state err",
    path = "",
    label = "",
    meta = null,
    onfetch,
  }: {
    message: Failure | string;
    className?: string;
    /** The file and the version shown, for the card that downloads it. */
    path?: string;
    label?: string;
    meta?: BinaryMeta | null;
    onfetch?: FetchLfs;
  } = $props();

  const notDownloaded = $derived(typeof message !== "string" && message.kind === "notDownloaded");
</script>

{#if notDownloaded && meta?.after?.lfs}
  <div class="state"><LfsBinaryCard {path} {meta} {onfetch} /></div>
{:else if notDownloaded && onfetch}
  <div class="state"><SideError {label} error={message} which="after" {onfetch} /></div>
{:else}
  <p class={className} role="alert">{message}</p>
{/if}

<style>
  .err {
    color: var(--bad-ink);
  }
</style>
