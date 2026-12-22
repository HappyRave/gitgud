<script lang="ts">
  import { onMount } from "svelte";
  import {
    cacheStats,
    clearPreviewCache,
    clearUnityCaches,
    hasCommitGraph,
    lfsCacheStats,
    lfsPrune,
    writeCommitGraph,
    type CacheStats,
    type LfsCacheStats,
  } from "$lib/api";
  import { modelCache, type ModelCacheStats } from "$lib/model/cache";
  import { formatBytes, plural } from "$lib/text";
  import LoadingBar from "$lib/components/chrome/LoadingBar.svelte";
  import { Action } from "./action.svelte";

  let {
    repoId,
    lfsInstalled,
    onerror,
  }: {
    repoId: number;
    /** git-lfs is installed, so an empty object store is still worth a row. */
    lfsInstalled: boolean;
    onerror: (message: string | null) => void;
  } = $props();

  let caches = $state<CacheStats | null>(null);
  let loadError = $state<string | null>(null);
  let models3d = $state<ModelCacheStats>(modelCache.stats());
  let commitGraph = $state<boolean | null>(null);
  let lfsStats = $state<LfsCacheStats | null>(null);
  let lfsRead = $state(false);
  const report = (m: string | null) => onerror(m);
  const clearingUnity = new Action(report);
  const clearingPreviews = new Action(report);
  const buildingGraph = new Action(report);
  const pruningLfs = new Action(report);

  const count = (n: number) => n.toLocaleString("en-US");

  function clearModels() {
    modelCache.clear();
    models3d = modelCache.stats();
  }

  onMount(() => {
    hasCommitGraph(repoId).then(
      (built) => (commitGraph = built),
      (err) => {
        console.error("hasCommitGraph:", err);
        commitGraph = null;
      },
    );
    lfsCacheStats(repoId)
      .then(
        (s) => (lfsStats = s),
        (err) => {
          console.error("lfsCacheStats:", err);
          lfsStats = null;
        },
      )
      .finally(() => (lfsRead = true));
    cacheStats(repoId).then(
      (s) => {
        loadError = null;
        caches = s;
      },
      (err) => {
        loadError = String(err);
        onerror(loadError);
      },
    );
  });
</script>

<h3>Caches</h3>
<p class="ab">What gitgud keeps to go faster. Clearing is safe: each rebuilds when next needed.</p>
{#if loadError && !caches}
  <p class="err" role="alert">{loadError}</p>
{:else if caches && lfsRead}
  <dl class="diag caches">
    <dt>Unity references</dt>
    <dd>
      <div class="gcache">
        <span>
          {plural(caches.metaFiles, ".meta file")} · {plural(caches.commitScans, "commit")} scanned · {plural(caches.modelInfos, "model")} read
        </span>
        <button
          type="button"
          disabled={clearingUnity.running}
          onclick={() => clearingUnity.run(async () => (caches = await clearUnityCaches(repoId)))}
        >
          {clearingUnity.running ? "Clearing…" : "Clear"}
        </button>
      </div>
      <span class="where" title={caches.guidIndexFile}
        >Memory, index saved to <span class="mono">{caches.guidIndexFile}</span>
        {caches.guidIndexBytes > 0 ? `(${formatBytes(caches.guidIndexBytes)})` : "(not written yet)"}</span
      >
    </dd>
    <dt>3D models</dt>
    <dd>
      <div class="gcache">
        <span>{plural(models3d.models, "model")} · {plural(models3d.materials, "material")} · ~{formatBytes(models3d.bytes)}</span>
        <button type="button" disabled={models3d.models + models3d.materials === 0} onclick={clearModels}>Clear</button>
      </div>
      <span class="where">Memory, shared by every repo, until gitgud closes</span>
    </dd>
    <dt>3D previews</dt>
    <dd>
      <div class="gcache">
        <span>
          {plural(caches.previewModels, "scene or prefab", "scenes & prefabs")} · {plural(caches.previewTextures, "texture")} · {formatBytes(caches.previewBytes)}
        </span>
        <button
          type="button"
          disabled={clearingPreviews.running || caches.previewBytes === 0}
          onclick={() => clearingPreviews.run(async () => (caches = await clearPreviewCache(repoId)))}
        >
          {clearingPreviews.running ? "Clearing…" : "Clear"}
        </button>
      </div>
      <span class="where" title={caches.previewCachePath}>Disk, kept across restarts, at <span class="mono">{caches.previewCachePath}</span></span>
    </dd>
    <dt>Commit graph</dt>
    <dd>
      <div class="gcache">
        <span>{caches.commitGraphBytes === null ? "Not built" : formatBytes(caches.commitGraphBytes)}</span>
        <button
          type="button"
          disabled={buildingGraph.running}
          onclick={() =>
            buildingGraph.run(async () => {
              await writeCommitGraph(repoId);
              commitGraph = true;
              caches = await cacheStats(repoId);
            })}
        >
          {buildingGraph.running ? "Building…" : commitGraph ? "Rebuild" : "Build"}
        </button>
      </div>
      <span class="where mono" title={caches.commitGraphPath}>{caches.commitGraphPath}</span>
    </dd>
    {#if lfsStats && (lfsStats.objectCount > 0 || lfsInstalled)}
      <dt>LFS objects</dt>
      <dd>
        <div class="gcache">
          <span>
            {plural(lfsStats.objectCount, "object")} · {formatBytes(lfsStats.totalBytes)}
            {#if lfsStats.prunableCount > 0}
              · {count(lfsStats.prunableCount)} prunable ({formatBytes(lfsStats.prunableBytes)})
            {/if}
          </span>
          <button
            type="button"
            disabled={pruningLfs.running || lfsStats.prunableCount === 0}
            onclick={() => pruningLfs.run(async () => (lfsStats = await lfsPrune(repoId)))}
          >
            {pruningLfs.running ? "Pruning…" : "Prune"}
          </button>
        </div>
        <span class="where mono" title={caches.lfsObjectsPath}>{caches.lfsObjectsPath}</span>
      </dd>
    {/if}
  </dl>
  {#if clearingUnity.running || clearingPreviews.running || buildingGraph.running || pruningLfs.running}
    <LoadingBar
      label={pruningLfs.running
        ? "Pruning LFS objects…"
        : buildingGraph.running
          ? "Writing commit-graph…"
          : "Clearing cache…"}
    />
  {/if}
{:else}
  <dl class="diag caches" aria-busy="true" aria-label="Measuring caches">
    {#each ["Unity references", "3D models", "3D previews", "Commit graph", ...(lfsInstalled ? ["LFS objects"] : [])] as name (name)}
      <dt>{name}</dt>
      <dd>
        <div class="gcache">
          <span class="skel" style:width="220px"></span>
          <span class="skel btn" style:width="52px"></span>
        </div>
        <span class="where">
          {#if name === "3D models"}
            <span class="skel" style:width="70%"></span>
            {#if clearingUnity.running || clearingPreviews.running || buildingGraph.running || pruningLfs.running}
    <LoadingBar
      label={pruningLfs.running
        ? "Pruning LFS objects…"
        : buildingGraph.running
          ? "Writing commit-graph…"
          : "Clearing cache…"}
    />
  {/if}
{:else}
            <span class="mono"><span class="skel" style:width="70%"></span></span>
          {/if}
        </span>
      </dd>
    {/each}
  </dl>
{/if}

<style>
  .caches dd {
    display: grid;
    gap: 2px;
  }
  .caches dd .gcache {
    justify-content: space-between;
  }
  .where {
    color: var(--muted);
    font-size: 10.5px;
  }
</style>
