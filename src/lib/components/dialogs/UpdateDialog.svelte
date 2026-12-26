<script lang="ts">
  import { onMount } from "svelte";
  import { openExternalUrl, type UpdateInfo, updateInstall } from "$lib/api";
  import { jobCenter } from "$lib/jobs/center.svelte";
  import { lostGoingBack, openWhatsNew } from "$lib/updates/whatsNew.svelte";
  import Dialog from "$lib/components/chrome/Dialog.svelte";
  import Icon from "$lib/components/chrome/Icon.svelte";
  import LoadingBar from "$lib/components/chrome/LoadingBar.svelte";

  const LOST_SHOWN = 4;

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
  const percent = $derived.by(() => {
    if (!installing) {
      return null;
    }
    const b = jobCenter.live.find((j) => j.kind === "update")?.progress?.bytes;
    return b && b.total ? Math.min(100, Math.round((b.done / b.total) * 100)) : null;
  });
  let error = $state<string | null>(null);
  let goButton = $state<HTMLButtonElement | null>(null);

  /** What going back takes away until the next release: the dev builds' items, newest first. */
  const lost = $derived(offer.older ? lostGoingBack(offer.version).flatMap((n) => n.items) : []);
  const title = $derived(offer.older ? `Go back to ${offer.version}?` : `gitgud ${offer.version} is out`);

  onMount(() => goButton?.focus());

  function allNotes() {
    onlater();
    openWhatsNew(offer.current);
  }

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

<Dialog {title} width={520} layer="var(--z-over-modal)" oncancel={() => !installing && onlater()} onsubmit={() => !installing && install()}>
  {#if offer.older}
    <p>gitgud installs {offer.version} and restarts. Your repos, Library and settings stay as they are.</p>
    {#if lost.length}
      <div class="notes">
        <span class="ab">What you'd lose until the next release:</span>
        <ul>
          {#each lost.slice(0, LOST_SHOWN) as item, i (i)}<li>{item}</li>{/each}
        </ul>
        {#if lost.length > LOST_SHOWN}
          <p class="more">and {lost.length - LOST_SHOWN} more · <button type="button" class="link" onclick={allNotes}>all notes</button></p>
        {/if}
      </div>
    {/if}
    <p class="ab small">Not undoable with Ctrl+Z. Switch back to Dev any time to get this build again.</p>
  {:else}
    <p class="ab">
      <span class="badge {offer.channel === 'dev' ? 'dev' : 'rel'}">{offer.channel}</span>
      You have {offer.current}.{#if offer.portable} This is a portable copy: download the new one from the release page.{/if}
    </p>
    {#if offer.notes}
      <div class="notes pre">{offer.notes}</div>
    {/if}
  {/if}
  {#if installing}
    <LoadingBar label="Downloading gitgud {offer.version}" value={percent === null ? null : percent / 100} stacked />
  {/if}
  {#if error}
    <p class="flag">{error}</p>
  {/if}
  {#snippet footer()}
    {#if !offer.older}
      <button type="button" disabled={installing} onclick={onskip}>Skip this version</button>
    {/if}
    <span class="sp"></span>
    <button type="button" disabled={installing} onclick={onlater}
      ><span class="run">{offer.older ? "Cancel" : "Later"} <span class="k">Esc</span></span></button
    >
    <button type="submit" class="pri" bind:this={goButton} disabled={installing}>
      {#if installing}
        Installing… {percent ?? ""}{percent === null ? "" : "%"}
      {:else if offer.portable}
        Download
      {:else}
        <span class="run"
          >{offer.older ? `Install ${offer.version} and restart` : "Install and restart"}
          <span class="k"><Icon name="kEnter" /></span></span
        >
      {/if}
    </button>
  {/snippet}
</Dialog>

<style>
  .notes {
    max-height: 240px;
    overflow: auto;
    padding: 8px 10px;
    border: 1px solid var(--line);
    border-radius: 7px;
    background: var(--bg);
    font-size: 12px;
  }
  .notes.pre {
    white-space: pre-wrap;
  }
  .notes ul {
    margin: 4px 0 0;
    padding-left: 18px;
  }
  .more {
    margin: 4px 0 0;
    color: var(--muted);
  }
  .small {
    font-size: 12px;
  }
</style>
