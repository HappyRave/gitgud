<script lang="ts">
  import type { MergeRow } from "$lib/api";
  import { resultSources } from "$lib/merge/property";
  import type { ResultDraft } from "$lib/merge/resultDraft.svelte";
  import { TINT } from "$lib/model/compare";
  import ModelViewer from "$lib/components/viewers/ModelViewer.svelte";

  let {
    repoId,
    path,
    draft,
    rows,
    since,
    yoursLabel,
    theirsLabel,
    onbuild,
    el = $bindable(null),
  }: {
    repoId: number;
    path: string;
    draft: ResultDraft;
    rows: MergeRow[];
    /** Picks made since the build. */
    since: number;
    yoursLabel: string;
    theirsLabel: string;
    onbuild: () => void;
    el?: HTMLElement | null;
  } = $props();

  const built = $derived(draft.built);
  const sources = $derived(built ? resultSources(rows, built.picks) : null);
</script>

<section class="result" bind:this={el} aria-label="Merged result in 3D">
  <div class="ph">
    <span class="name">Result{built ? ` · built ${built.at}` : ""}</span>
    {#if draft.building}<span class="ct">· building…</span>{/if}
  </div>
  {#if since > 0 && !draft.building && !draft.error}
    <div class="stale" role="status">
      Out of date · {since} pick{since === 1 ? "" : "s"} since
      <span class="grow"></span>
      <button type="button" class="sm" onclick={onbuild}><span class="run">Rebuild <span class="k">R</span></span></button>
    </div>
  {/if}
  {#if draft.error}
    <div class="stale" role="alert">
      <span class="bad">{draft.error}</span>
      <span class="grow"></span>
      <button type="button" class="sm" onclick={onbuild}><span class="run">Retry <span class="k">R</span></span></button>
    </div>
  {:else if built}
    <div class="viewer">
      <ModelViewer {repoId} {path} after={{ label: "Merged result", at: { at: "draft" } }} bust={built.bust} {sources} />
    </div>
    <div class="legend" aria-label="Tint">
      <span><i style:background={TINT.yours}></i>from {yoursLabel}</span>
      <span><i style:background={TINT.theirs}></i>from {theirsLabel}</span>
      <span><i style:background={TINT.clash}></i>conflict</span>
      <span class="muted">white: unchanged · Changes shading</span>
    </div>
  {:else}
    <p class="note">Building the result…</p>
  {/if}
</section>

<style>
  .result {
    display: flex;
    flex-direction: column;
    min-height: 0;
    min-width: 0;
    border-left: 1px solid var(--line);
  }
  .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    text-transform: none;
    letter-spacing: 0;
  }
  .viewer {
    flex: 1;
    min-height: 0;
    display: flex;
  }
  .stale {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 4px 10px;
    background: var(--warn);
    color: var(--warn-ink);
    font-size: 11.5px;
  }
  .legend {
    display: flex;
    flex-wrap: wrap;
    gap: 4px 12px;
    padding: 5px 10px;
    border-top: 1px solid var(--line);
    font-size: 11px;
  }
  .legend i {
    display: inline-block;
    width: 9px;
    height: 9px;
    border-radius: 2px;
    margin-right: 5px;
    vertical-align: -1px;
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--fg) 25%, transparent);
  }
  .note {
    margin: 10px;
    color: var(--muted);
  }
</style>
