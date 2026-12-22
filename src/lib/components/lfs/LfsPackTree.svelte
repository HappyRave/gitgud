<script lang="ts">
  import { SvelteSet } from "svelte/reactivity";
  import type { Level, LfsPlan, Pack, PlanFile } from "$lib/api";
  import { childrenOf, packName, under } from "$lib/lfs/partial";
  import { toggleSet } from "$lib/util";
  import { formatBytes } from "$lib/text";
  import Icon from "$lib/components/chrome/Icon.svelte";
  import LfsGauge from "./LfsGauge.svelte";
  import LfsLevelControl from "./LfsLevelControl.svelte";

  const FOLDER_STEP = 200;

  let {
    pack,
    index,
    plan,
    files,
    disabled,
    cancelling,
    workingHere,
    onclose,
    onlevel,
    oncancel,
    onkeep,
  }: {
    pack: Pack;
    index: number;
    plan: LfsPlan;
    files: PlanFile[];
    disabled: boolean;
    cancelling: boolean;
    workingHere: boolean;
    onclose: () => void;
    onlevel: (level: Level) => void;
    oncancel: () => void;
    onkeep: (path: string) => void;
  } = $props();

  const folders = new SvelteSet<string>();
  let folderLimits = $state<Record<string, number>>({});
  $effect(() => {
    void pack.path;
    folderLimits = {};
  });
</script>

{#snippet tree(list: PlanFile[], base: string, depth: number)}
  {@const allNodes = childrenOf(list, base)}
  {@const limit = folderLimits[base] ?? FOLDER_STEP}
  {#each allNodes.slice(0, limit) as n (n.path)}
    {@const whole = n.parts.cloud.bytes === 0}
    <div class="row" style:padding-left="{8 + depth * 14}px">
      {#if n.folder}
        <button
          type="button"
          class="caret"
          aria-label="{folders.has(n.path) ? 'Collapse' : 'Expand'} {n.path}"
          aria-expanded={folders.has(n.path)}
          onclick={() => toggleSet(folders, n.path)}
        >
          <Icon name={folders.has(n.path) ? "folderOpen" : "folder"} />
        </button>
      {:else}
        <span class="ic" title={n.onDiskBytes ? "On this PC" : "In the cloud"}>{#if !n.onDiskBytes}<Icon name="cloud" />{/if}</span>
      {/if}
      <span class="nm" class:mono={!n.folder} title={n.path}>{n.name}{n.folder ? "/" : ""}</span>
      <LfsGauge parts={n.parts} total={n.bytes} thin />
      <span class="sz">{formatBytes(n.bytes)}{n.folder ? ` · ${n.files.toLocaleString()}` : ""}</span>
      {#if plan.partial && !whole}
        <button type="button" class="sm" aria-label="Keep {n.path}" onclick={() => onkeep(n.path)}>Keep</button>
      {:else}
        <span></span>
      {/if}
    </div>
    {#if n.folder && folders.has(n.path)}
      {@render tree(under(list, n.path), n.path, depth + 1)}
    {/if}
  {/each}
  {#if allNodes.length > limit}
    <div class="row" style:padding-left="{8 + depth * 14}px">
      <button
        type="button"
        class="sm"
        onclick={() => (folderLimits = { ...folderLimits, [base]: limit + FOLDER_STEP })}
      >
        Show {Math.min(FOLDER_STEP, allNodes.length - limit)} more of {allNodes.length - limit}
      </button>
    </div>
  {/if}
{/snippet}

<div class="panel" role="region" aria-label="{packName(pack)} files">
  <div class="phead">
    <button type="button" class="sm" aria-label="Back to the packs" onclick={onclose}><Icon name="caret" /></button>
    <b>{packName(pack)}</b>
    <span class="mu">{formatBytes(pack.total.bytes)} · {pack.path}</span>
    <span class="sp"></span>
    <div class="ctrl">
      <LfsLevelControl {pack} {index} {plan} {disabled} {cancelling} {workingHere} onselect={onlevel} {oncancel} />
    </div>
  </div>
  <div class="rows">
    {@render tree(files, pack.path, 0)}
  </div>
</div>

<style>
  .panel {
    position: absolute;
    inset: 0;
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 8px;
    display: grid;
    grid-template-rows: auto minmax(0, 1fr);
    overflow: hidden;
  }
  .phead {
    display: flex;
    gap: 8px;
    align-items: center;
    padding: 8px 10px;
    border-bottom: 1px solid var(--line);
    min-width: 0;
  }
  .mu {
    color: var(--muted);
  }
  .phead .mu {
    font-size: 11.5px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .ctrl {
    flex: none;
  }
  .rows {
    overflow: auto;
    padding: 4px 0;
  }
  .row {
    display: grid;
    grid-template-columns: 18px minmax(0, 1fr) 120px 110px 54px;
    gap: 8px;
    align-items: center;
    padding-block: 2px;
    padding-right: 10px;
  }
  .caret {
    width: 18px;
    height: 18px;
    padding: 0;
    border: 0;
    background: none;
    color: var(--muted);
    cursor: default;
  }
  .ic {
    color: var(--muted);
    text-align: center;
  }
  .nm {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .sz {
    font: 11px var(--mono);
    color: var(--muted);
    text-align: right;
    white-space: nowrap;
  }
</style>
