<script lang="ts">
  import type { LfsPlan } from "$lib/api";
  import { PART_ABOUT, PART_LABEL, PARTS, donut } from "$lib/lfs/partial";
  import { formatBytes } from "$lib/text";

  let {
    plan,
    planning,
    working,
    partial,
    ondownload,
    onmakepartial,
  }: {
    plan: LfsPlan;
    planning: boolean;
    working: boolean;
    partial: boolean;
    ondownload: () => void;
    onmakepartial: () => void;
  } = $props();
</script>

<section class="sum" aria-label="Summary">
  <div class="donut" style:background={donut(plan, "var(--lfs-cloud)")}>
    <span>
      <b>{formatBytes(plan.onDisk.bytes)}</b>
      <small class="mu"
        >{#if partial}local<br />of {formatBytes(plan.total.bytes)}{:else}local,<br />{formatBytes(plan.onDisk.bytes - plan.freeable.bytes)} used{/if}</small
      >
    </span>
  </div>
  <div class="big">
    {#if partial}
      <div class="title">
        <b>{formatBytes(plan.parts.cloud.bytes)} not downloaded</b>
        <span class="mu">· fetched automatically when a followed scene requires it</span>
        {#if planning && !working}<span class="mu">· updating…</span>{/if}
      </div>
    {:else}
      <div class="title">
        <b>{formatBytes(plan.freeable.bytes)} not used by followed scenes</b>
        {#if planning}<span class="mu">· updating…</span>{/if}
      </div>
      <p class="mu lead">Partial download keeps followed scenes, files Unity always loads, and all model meshes.</p>
    {/if}
    <div class="legend">
      {#each PARTS as part (part)}
        {#if plan.parts[part].bytes || part === "scenes" || part === "cloud"}
          {@const unused = part === "cloud" && !partial}
          <div title={unused ? "Not used by any followed scene." : PART_ABOUT[part]}><i class={part}></i><span>{unused ? "Not used by followed scenes" : PART_LABEL[part]}</span><span class="v">{formatBytes(plan.parts[part].bytes)}</span></div>
        {/if}
      {/each}
    </div>
    {#if partial && plan.toDownload.files > 0 && !working}
      <div class="todo">
        <span>{formatBytes(plan.toDownload.bytes)} required by followed scenes is not downloaded.</span>
        <button type="button" class="sm pri" onclick={ondownload}>Download {formatBytes(plan.toDownload.bytes)}</button>
      </div>
    {/if}
    {#if !partial}
      <div><button type="button" class="pri" disabled={working || planning} onclick={onmakepartial}>Switch to partial download · free {formatBytes(plan.freeable.bytes)}</button></div>
    {/if}
  </div>
</section>

<style>
  .mu {
    color: var(--muted);
  }
  .sum {
    display: grid;
    grid-template-columns: 120px minmax(0, 1fr);
    gap: 18px;
    align-items: center;
  }
  .donut {
    width: 120px;
    height: 120px;
    border-radius: 50%;
    display: grid;
    place-items: center;
  }
  .donut > span {
    width: 84px;
    height: 84px;
    border-radius: 50%;
    background: var(--panel);
    display: grid;
    place-content: center;
    text-align: center;
    line-height: 1.2;
  }
  .donut b {
    font-size: 16px;
  }
  .donut small {
    font-size: 10.5px;
  }
  .big {
    display: grid;
    gap: 8px;
    min-width: 0;
  }
  .title b {
    font-size: 15px;
  }
  .lead {
    margin: 0;
    font-size: 12px;
  }
  .legend {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(190px, 1fr));
    gap: 4px 14px;
    font-size: 12px;
  }
  .legend div {
    display: grid;
    grid-template-columns: 10px minmax(0, 1fr) auto;
    gap: 7px;
    align-items: center;
  }
  .legend i {
    display: block;
    width: 10px;
    height: 10px;
    border-radius: 3px;
  }
  i.scenes {
    background: var(--lfs-scenes);
  }
  i.always {
    background: var(--lfs-always);
  }
  i.kept {
    background: var(--lfs-kept);
  }
  i.shapes {
    background: var(--lfs-shapes);
  }
  i.cloud {
    background: var(--lfs-cloud);
    box-shadow: inset 0 0 0 1px var(--line);
  }
  .legend .v {
    font: 11px var(--mono);
    color: var(--muted);
  }
  .todo {
    display: flex;
    gap: 8px;
    align-items: center;
    font-size: 12px;
  }
  @media (max-width: 760px) {
    .sum {
      grid-template-columns: minmax(0, 1fr);
    }
  }
</style>
