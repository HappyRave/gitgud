<script lang="ts">
  import { onMount } from "svelte";
  import { onUpdateProgress, openExternalUrl, type UpdateInfo, updateInstall } from "$lib/api";
  import { listenWhileMounted } from "$lib/listen";
  import Dialog from "./Dialog.svelte";
  import Icon from "./Icon.svelte";
  import LoadingBar from "./LoadingBar.svelte";

  let {
    offer,
    onskip,
    onlater,
  }: {
    offer: UpdateInfo;
    onskip: () => void;
    onlater: () => void;
  } = $props();

  let installing = $state(false);
  let percent = $state<number | null>(null);
  let error = $state<string | null>(null);
  let goButton = $state<HTMLButtonElement | null>(null);
  listenWhileMounted(
    onUpdateProgress((p) => {
      percent = p.total ? Math.min(100, Math.round((p.downloaded / p.total) * 100)) : null;
    }),
  );

  onMount(() => goButton?.focus());

  async function install() {
    error = null;
    if (offer.portable) {
      try {
        await openExternalUrl(offer.page);
        onlater();
      } catch (e) {
        error = String(e);
      }
      return;
    }
    installing = true;
    try {
      // Doesn't come back on success: the installer replaces gitgud and starts it again.
      await updateInstall();
    } catch (e) {
      error = String(e);
      installing = false;
    }
  }
</script>

<Dialog title="gitgud {offer.version} is out" width={520} layer={60} oncancel={() => !installing && onlater()} onsubmit={() => !installing && install()}>
  <p class="ab">You have {offer.current}.{#if offer.portable} This is a portable copy: download the new one from the release page.{/if}</p>
  {#if offer.notes}
    <div class="notes">{offer.notes}</div>
  {/if}
  {#if installing}
    <LoadingBar label="Downloading gitgud {offer.version}" value={percent === null ? null : percent / 100} stacked />
  {/if}
  {#if error}
    <p class="flag">{error}</p>
  {/if}
  {#snippet footer()}
    <button type="button" disabled={installing} onclick={onskip}>Skip this version</button>
    <span class="sp"></span>
    <button type="button" disabled={installing} onclick={onlater}><span class="run">Later <span class="k">Esc</span></span></button>
    <button type="submit" class="pri" bind:this={goButton} disabled={installing}>
      {#if installing}
        Installing… {percent ?? ""}{percent === null ? "" : "%"}
      {:else if offer.portable}
        Download
      {:else}
        <span class="run">Install and restart <span class="k"><Icon name="kEnter" /></span></span>
      {/if}
    </button>
  {/snippet}
</Dialog>

<style>
  .notes {
    max-height: 240px;
    overflow: auto;
    white-space: pre-wrap;
    padding: 8px 10px;
    border: 1px solid var(--line);
    border-radius: 7px;
    background: var(--bg);
    font-size: 12px;
  }
</style>
