<script lang="ts">
  import type { Level, LfsPlan, Pack, Progress } from "$lib/api";
  import { packName, stem, why } from "$lib/lfs/partial";
  import { formatBytes } from "$lib/text";
  import ClayPicture from "$lib/components/viewers/ClayPicture.svelte";
  import LfsGauge from "./LfsGauge.svelte";
  import LfsLevelControl from "./LfsLevelControl.svelte";

  let {
    repoId,
    pack,
    index,
    plan,
    inCloud,
    signal,
    workingLabel,
    progress,
    disabled,
    cancelling,
    onopen,
    onlevel,
    oncancel,
  }: {
    repoId: number;
    pack: Pack;
    index: number;
    plan: LfsPlan;
    inCloud: ReadonlySet<string>;
    signal: AbortSignal;
    workingLabel: string | null;
    progress: Progress | null;
    disabled: boolean;
    cancelling: boolean;
    onopen: () => void;
    onlevel: (level: Level) => void;
    oncancel: () => void;
  } = $props();

  const busy = $derived(workingLabel !== null);
  const drawable = (slot: number) => {
    const p = pack.prefabs[slot];
    return p && pack.level !== "lean" && !inCloud.has(p) ? p : null;
  };
</script>

<div
  class="card"
  class:busy
  role="button"
  tabindex="0"
  aria-label="Open {packName(pack)}"
  onclick={onopen}
  onkeydown={(e) => {
    if ((e.key === "Enter" || e.key === " ") && e.target === e.currentTarget) {
      e.preventDefault();
      onopen();
    }
  }}
>
  <div class="pics" aria-hidden="true">
    {#each [0, 1, 2] as slot (slot)}
      <div title={pack.prefabs[slot] ? stem(pack.prefabs[slot]) : ""}>
        <ClayPicture {repoId} path={drawable(slot)} {signal} />
      </div>
    {/each}
  </div>
  <div class="body">
    <div class="t">
      <b title={pack.path}>{packName(pack)}</b>
      {#if pack.new}<span class="chip w">new</span>{/if}
      {#if pack.sandbox}<span class="chip">sandbox</span>{/if}
      <span class="m">{formatBytes(pack.total.bytes)}</span>
    </div>
    <LfsGauge parts={pack.parts} total={pack.total.bytes} freeable={pack.freeable.bytes} />
    <div class="why">
      {#if busy}
        {workingLabel}{progress ? ` ${progress.percent}%` : ""}
      {:else}
        {why(pack, formatBytes)}
      {/if}
    </div>
    <LfsLevelControl {pack} {index} {plan} {disabled} {cancelling} workingHere={busy} onselect={onlevel} {oncancel} />
  </div>
</div>

<style>
  .card {
    border: 1px solid var(--line);
    border-radius: 8px;
    background: var(--bg);
    overflow: hidden;
    cursor: default;
    text-align: left;
    display: grid;
  }
  .card:hover,
  .card:focus-visible {
    border-color: var(--l0);
  }
  .pics {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 1px;
    background: var(--line);
  }
  .pics div {
    height: 58px;
    display: grid;
    place-items: center;
    background: var(--hover);
    color: var(--muted);
  }
  .body {
    display: grid;
    gap: 6px;
    padding: 8px 10px 9px;
  }
  .t {
    display: flex;
    gap: 6px;
    align-items: center;
    min-width: 0;
  }
  .t b {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .t .m {
    margin-left: auto;
    font: 11px var(--mono);
    color: var(--muted);
  }
  .why {
    font-size: 11.5px;
    color: var(--muted);
    min-height: 16px;
  }
  .card.busy .why {
    color: var(--fg);
  }
</style>
