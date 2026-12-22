<script lang="ts">
  import { onMount } from "svelte";
  import { openExternalUrl } from "$lib/api";
  import { prefs, setUpdateEvery, UPDATE_EVERIES, type UpdateEvery } from "$lib/prefs.svelte";
  import {
    checkForUpdates,
    chooseChannel,
    loadChannelHeads,
    offerGoingBack,
    standing,
    updates,
  } from "$lib/updates.svelte";
  import { APP_VERSION, BUILD_CHANNEL, type Channel } from "$lib/version";
  import { openWhatsNew } from "$lib/whatsNew.svelte";

  let { onclose }: { onclose: () => void } = $props();

  const portable = $derived(updates.heads?.portable ?? false);

  const EVERY_LABELS: Record<UpdateEvery, string> = {
    never: "Never",
    startup: "At startup",
    "6h": "At startup and every 6 hours",
    "1h": "At startup and every hour",
    "15m": "At startup and every 15 minutes",
  };
  const CHANNELS: { id: Channel; label: string; about: string }[] = [
    { id: "release", label: "Release", about: "what most people run" },
    { id: "dev", label: "Dev", about: "test builds, newest first, may break" },
  ];
  const RELEASES = "https://github.com/HappyRave/gitgud/releases/tag/v";

  const release = $derived(updates.heads?.release.version ?? null);
  const where = $derived(prefs.updateChannel === "release" && BUILD_CHANNEL === "dev" ? standing(release) : null);
  const releaseError = $derived(prefs.updateChannel === "release" ? updates.heads?.release.error : null);

  const day = (secs: number | null) =>
    secs == null ? "" : new Date(secs * 1000).toLocaleDateString("en-GB", { day: "numeric", month: "short" });

  function ago(ms: number | null): string {
    if (ms == null) {
      return "";
    }
    const min = Math.round((Date.now() - ms) / 60_000);
    return min < 1 ? "checked just now" : min < 60 ? `checked ${min} min ago` : `checked ${Math.round(min / 60)} h ago`;
  }

  function notes(version: string | null) {
    onclose();
    openWhatsNew(version);
  }

  let linkError = $state<string | null>(null);

  function goBack() {
    if (portable && release) {
      linkError = null;
      openExternalUrl(`${RELEASES}${release}`).catch((err) => (linkError = String(err)));
    } else {
      void offerGoingBack();
    }
  }

  onMount(() => void loadChannelHeads());
</script>

<div class="sec-h">
  <h3>Updates</h3>
  <div class="seg" role="group" aria-label="Update channel">
    {#each CHANNELS as c (c.id)}
      <button
        type="button"
        class="sm"
        class:on={prefs.updateChannel === c.id}
        aria-pressed={prefs.updateChannel === c.id}
        disabled={updates.checking}
        onclick={() => chooseChannel(c.id)}>{c.label}</button
      >
    {/each}
  </div>
</div>

<p class="running">
  Running <b class="mono">{APP_VERSION}</b>
  <span class="badge {BUILD_CHANNEL === 'dev' ? 'dev' : 'rel'}">{BUILD_CHANNEL}</span>
  {#if updates.checkedAt}<span class="muted">· {ago(updates.checkedAt)}</span>{/if}
</p>

{#if releaseError}
  <div class="notice err" role="alert">
    <p><b>Couldn't check Release:</b> <span class="mono">{releaseError}</span></p>
    <p class="acts">
      <button type="button" class="sm" onclick={() => loadChannelHeads()}>Retry</button>
      <span class="muted">You're on Release; the next check tries again.</span>
    </p>
  </div>
{:else if where === "ahead" && release}
  <div class="notice">
    <p>
      <b>You're ahead of Release.</b>
      {portable
        ? `You'll be told when a release newer than ${APP_VERSION.replace(/-dev\.\d+$/, "")} ships.`
        : "This build stays until a release passes it: you'll get the next release when it ships."}
    </p>
    <p class="acts">
      <button type="button" class="sm" disabled={updates.checking} onclick={goBack}>
        {portable ? `Download ${release}…` : `Go back to ${release} now…`}
      </button>
      <span class="muted">{portable ? "portable copy: opens the release page" : "older · restarts"}</span>
    </p>
  </div>
{/if}
{#if updates.headsError}<p class="err" role="alert">{updates.headsError}</p>{/if}
{#if linkError}<p class="err" role="alert">{linkError}</p>{/if}

<div class="cards">
  {#each CHANNELS as c (c.id)}
    {@const head = updates.heads?.[c.id]}
    {@const chosen = prefs.updateChannel === c.id}
    <div class="card {c.id}" class:active={chosen} aria-label="{c.label} channel">
      <div class="card-h">
        <span class="badge {c.id === 'dev' ? 'dev' : 'rel'}">{c.id}</span>
        <span class="card-t">{c.label}</span>
        {#if chosen}<span class="badge">{BUILD_CHANNEL === c.id ? "in use" : "chosen"}</span>{/if}
      </div>
      <p class="ver mono">
        {#if head?.version}{head.version}{:else if head?.error && !chosen}<span class="muted">unknown</span>{:else if !updates.heads}…{:else}—{/if}
      </p>
      <p class="row">{head?.date ? `${day(head.date)} · ` : ""}{c.about}</p>
      <div class="card-act">
        <button type="button" class="ghost sm" onclick={() => notes(c.id === "release" ? release : (head?.version ?? null))}>
          What's new
        </button>
      </div>
    </div>
  {/each}
</div>

<dl class="diag">
  <dt>Check for updates</dt>
  <dd>
    <select
      value={prefs.updateEvery}
      aria-label="Check for updates"
      onchange={(e) => setUpdateEvery(e.currentTarget.value as UpdateEvery)}
    >
      {#each UPDATE_EVERIES as every (every)}
        <option value={every}>{EVERY_LABELS[every]}</option>
      {/each}
    </select>
    <button type="button" disabled={updates.checking} onclick={() => checkForUpdates(true)}>
      {updates.checking ? "Checking…" : "Check now"}
    </button>
    {#if updates.result}<span class="muted">{updates.result}</span>{/if}
  </dd>
</dl>
<div class="prefs">
  <p class="hint">Both channels keep your repos, Library and settings. Leaving Dev never loses work.</p>
</div>

<style>
  .sec-h {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin-bottom: 8px;
  }
  .sec-h h3 {
    margin: 0;
  }
  .running {
    display: flex;
    align-items: baseline;
    flex-wrap: wrap;
    gap: 6px;
    margin: 0 0 8px;
    font-size: 12px;
  }
  .notice {
    margin: 0 0 8px;
    padding: 8px 10px;
    border: 1px solid color-mix(in srgb, var(--l4) 45%, var(--line));
    border-radius: 7px;
    background: color-mix(in srgb, var(--l4) 8%, var(--bg));
    font-size: 12px;
  }
  .notice.err {
    border-color: color-mix(in srgb, var(--bad-ink) 40%, var(--line));
    background: var(--bad);
  }
  .notice p {
    margin: 0;
  }
  .notice .acts {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 6px;
  }
  .cards {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(220px, 1fr));
    gap: 8px;
    margin-bottom: 10px;
  }
  .card {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
    margin: 0;
    padding: 8px 10px;
    border: 1px solid var(--line);
    border-radius: 7px;
    background: var(--bg);
  }
  .card.active.release {
    border-color: var(--l0);
  }
  .card.active.dev {
    border-color: var(--l4);
  }
  .card-h {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .card-t {
    font: 600 12px var(--body);
    margin-right: auto;
  }
  .ver {
    margin: 2px 0 0;
    font-size: 14px;
    font-weight: 600;
  }
  .row {
    margin: 0;
    font-size: 12px;
    color: var(--muted);
  }
  .card-act {
    margin: 2px 0 0 -6px;
  }
  .muted {
    color: var(--muted);
  }
  .mono {
    font-family: var(--mono);
  }
</style>
