<script lang="ts">
  import { onMount } from "svelte";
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
  import { formatBytes } from "$lib/text";
  import { APP_VERSION } from "$lib/updates/version";
  import LoadingBar from "$lib/components/chrome/LoadingBar.svelte";
  import { Action } from "./action.svelte";

  let {
    activeRepoId,
    onerror,
    onupdates,
  }: {
    activeRepoId: number | null;
    onerror: (message: string | null) => void;
    onupdates: () => void;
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

  async function runOptimize(option: "manyFiles" | "fsmonitor", box: HTMLInputElement) {
    const id = activeRepoId;
    if (id == null) {
      return;
    }
    const on = box.checked;
    configOptimizedMsg = null;
    await configOptimize.run(async () => {
      configHealth = await optimizeRepoGitConfig(id, { [option]: on });
      configOptimizedMsg = "Saved";
    });
    if (!configOptimizedMsg) {
      box.checked = !on;
    }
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
    <span class="mono">{APP_VERSION}</span>
    <button type="button" class="link" onclick={onupdates}>Updates and channel</button>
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
            onchange={(e) => runOptimize("manyFiles", e.currentTarget)}
          />
          <span>manyFiles (index v{configHealth.indexVersion})</span>
        </label>
        <label class="chk">
          <input
            type="checkbox"
            checked={configHealth.fsmonitorEnabled}
            disabled={configOptimize.running}
            onchange={(e) => runOptimize("fsmonitor", e.currentTarget)}
          />
          <span>fsmonitor</span>
        </label>
        {#if configOptimizedMsg}<span class="ok">{configOptimizedMsg}</span>{/if}
      </dd>
    {/if}
  {/if}
</dl>
{#if indexRefresh.running || configClean.running || configOptimize.running}
  <LoadingBar
    label={configClean.running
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
