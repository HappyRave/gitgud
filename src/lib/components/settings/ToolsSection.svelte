<script lang="ts">
  import { onMount } from "svelte";
  import { version } from "../../../../package.json";
  import { aiProviders, recentTimings, refreshIndex, type AiProviderStatus, type TimingSample } from "$lib/api";
  import { prefs, setUpdateEvery, UPDATE_EVERIES, type UpdateEvery } from "$lib/prefs.svelte";
  import { checkForUpdates, updates } from "$lib/updates.svelte";
  import LoadingBar from "../LoadingBar.svelte";
  import { Action } from "./action.svelte";

  const EVERY_LABELS: Record<UpdateEvery, string> = {
    never: "Never",
    startup: "At startup",
    "6h": "At startup and every 6 hours",
    "1h": "At startup and every hour",
    "15m": "At startup and every 15 minutes",
  };

  let {
    activeRepoId,
    onerror,
  }: {
    activeRepoId: number | null;
    onerror: (message: string | null) => void;
  } = $props();

  let aiStatus = $state<AiProviderStatus | null>(null);
  let aiChecked = $state(false);
  let aiError = $state(false);
  let timings = $state<TimingSample[]>([]);
  let indexRefreshedMsg = $state<string | null>(null);
  const indexRefresh = new Action((m) => onerror(m));

  function runRefreshIndex() {
    const id = activeRepoId;
    if (id == null) {
      return;
    }
    indexRefreshedMsg = null;
    indexRefresh.run(async () => {
      await refreshIndex(id);
      indexRefreshedMsg = "Refreshed";
      timings = await recentTimings().catch(() => timings);
    });
  }

  onMount(() => {
    aiProviders()
      .then((a) => {
        aiStatus = a;
        aiChecked = true;
      })
      .catch((err) => {
        console.error("ai providers:", err);
        aiStatus = null;
        aiError = true;
        aiChecked = true;
      });
    recentTimings()
      .then((t) => (timings = t))
      .catch((err) => {
        console.error("recent timings:", err);
        timings = [];
      });
  });
</script>

<h3>Tools &amp; Diagnostics</h3>
<dl class="diag">
  <dt>gitgud</dt>
  <dd class="gcache">
    <span class="mono">{version}</span>
    <button type="button" disabled={updates.checking} onclick={() => checkForUpdates(true)}>
      {updates.checking ? "Checking…" : "Check for updates"}
    </button>
    {#if updates.result}<span class="ab">{updates.result}</span>{/if}
  </dd>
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
  </dd>
  <dt>AI CLIs</dt>
  <dd>
    {#if !aiChecked}
      Checking…
    {:else if aiError}
      Unavailable
    {:else if aiStatus && aiStatus.cliAvailable.length > 0}
      {aiStatus.cliAvailable.join(", ")}
    {:else if aiStatus?.configuredEnvKey}
      API key env var detected
    {:else}
      None detected on PATH
    {/if}
  </dd>
  {#if activeRepoId != null}
    <dt>Git index</dt>
    <dd class="gcache">
      <button type="button" disabled={indexRefresh.running} onclick={runRefreshIndex}>
        {indexRefresh.running ? "Refreshing…" : "Refresh index"}
      </button>
      {#if indexRefreshedMsg}<span class="ok">{indexRefreshedMsg}</span>{/if}
    </dd>
  {/if}
</dl>
{#if updates.checking || indexRefresh.running}
  <LoadingBar label={updates.checking ? "Checking for updates…" : "Refreshing Git index…"} />
{/if}
{#if timings.length > 0}
  <details class="latency">
    <summary>Local latency ({timings.length} recent ops)</summary>
    <ul class="lat-list">
      {#each timings.slice(0, 10) as sample, i (`${sample.op}:${sample.at}:${i}`)}
        <li><span class="lat-op">{sample.op}</span><span class="mono">{sample.elapsedMs} ms</span></li>
      {/each}
    </ul>
  </details>
{/if}

<style>
  .latency {
    margin-top: 10px;
    font-size: 11.5px;
  }
  .latency summary {
    cursor: default;
    color: var(--muted);
  }
  .lat-list {
    list-style: none;
    margin: 6px 0 0;
    padding: 0;
    display: grid;
    gap: 2px;
  }
  .lat-list li {
    display: flex;
    justify-content: space-between;
    gap: 12px;
  }
  .lat-op {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>
