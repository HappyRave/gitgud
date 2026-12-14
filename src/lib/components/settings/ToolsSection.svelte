<script lang="ts">
  import { onMount } from "svelte";
  import { version } from "../../../../package.json";
  import {
    aiProviders,
    cleanRepoConfig,
    optimizeRepoGitConfig,
    recentTimings,
    refreshIndex,
    repoConfigHealth,
    type AiProviderStatus,
    type RepoConfigHealth,
    type TimingSample,
  } from "$lib/api";
  import { prefs, setUpdateEvery, UPDATE_EVERIES, type UpdateEvery } from "$lib/prefs.svelte";
  import { formatBytes } from "$lib/text";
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
  let configHealth = $state<RepoConfigHealth | null>(null);
  let configError = $state<string | null>(null);
  let configCleanedMsg = $state<string | null>(null);
  let configOptimizedMsg = $state<string | null>(null);
  let indexRefreshedMsg = $state<string | null>(null);
  const indexRefresh = new Action((m) => onerror(m));
  const configClean = new Action((m) => onerror(m));
  const configOptimize = new Action((m) => onerror(m));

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

  function runCleanConfig() {
    const id = activeRepoId;
    const h = configHealth;
    if (id == null || !h) {
      return;
    }
    const setAccess = !h.bitbucketAccessConfigured && h.bitbucketLfsHost != null;
    configCleanedMsg = null;
    configClean.run(async () => {
      configHealth = await cleanRepoConfig(id, setAccess);
      configCleanedMsg = setAccess ? "Cleaned · Bitbucket LFS access set" : "Cleaned";
    });
  }

  function runOptimize(opts: { manyFiles?: boolean; fsmonitor?: boolean }) {
    const id = activeRepoId;
    if (id == null) {
      return;
    }
    configOptimizedMsg = null;
    configOptimize.run(async () => {
      configHealth = await optimizeRepoGitConfig(id, opts);
      configOptimizedMsg = "Saved";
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
    if (activeRepoId != null) {
      repoConfigHealth(activeRepoId)
        .then((h) => (configHealth = h))
        .catch((err) => (configError = String(err)));
    }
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
    {#if configError}
      <dt>Git config</dt>
      <dd class="bad" role="alert">Can't be read: {configError}</dd>
    {:else if configHealth}
      <dt>Git config</dt>
      <dd class="gcache">
        {#if configHealth.staleLfsVerifyEntries > 0}
          <span class="mono">
            {configHealth.staleLfsVerifyEntries} stale LFS {configHealth.staleLfsVerifyEntries === 1 ? "entry" : "entries"} · {formatBytes(configHealth.configBytes)}
          </span>
          <button type="button" disabled={configClean.running} onclick={runCleanConfig}>
            {configClean.running ? "Cleaning…" : "Clean config"}
          </button>
        {:else}
          <span class="mono">{formatBytes(configHealth.configBytes)}</span>
          <span class="ok">{configCleanedMsg ?? "Clean"}</span>
        {/if}
      </dd>
      <dt>Large repo</dt>
      <dd class="gcache">
        <label class="chk">
          <input
            type="checkbox"
            checked={configHealth.manyFilesEnabled}
            disabled={configOptimize.running}
            onchange={(e) => runOptimize({ manyFiles: e.currentTarget.checked })}
          />
          <span>manyFiles (index v{configHealth.indexVersion})</span>
        </label>
        <label class="chk">
          <input
            type="checkbox"
            checked={configHealth.fsmonitorEnabled}
            disabled={configOptimize.running}
            onchange={(e) => runOptimize({ fsmonitor: e.currentTarget.checked })}
          />
          <span>fsmonitor</span>
        </label>
        {#if configOptimizedMsg}<span class="ok">{configOptimizedMsg}</span>{/if}
      </dd>
    {/if}
  {/if}
</dl>
{#if updates.checking || indexRefresh.running || configClean.running || configOptimize.running}
  <LoadingBar
    label={updates.checking
      ? "Checking for updates…"
      : configClean.running
        ? "Cleaning Git config…"
        : configOptimize.running
          ? "Updating repo Git settings…"
          : "Refreshing Git index…"}
  />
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
