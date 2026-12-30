<script lang="ts">
  import { PREVIEW_CACHE_MAX_BYTES, type Moved } from "$lib/api";
  import { jobCenter } from "$lib/jobs/center.svelte";
  import type { StatName } from "$lib/prefs.svelte";
  import { formatBytes, plural, repoName } from "$lib/text";
  import { diskOf, type Caches } from "$lib/vitals/caches.svelte";
  import { vitalsFeed } from "$lib/vitals/feed.svelte";
  import { markAt, marksOf } from "$lib/vitals/marks";
  import { agoText, lines, memoryOf, memoryTop, nearest, peak, speedTop, within, type Read } from "$lib/vitals/series";
  import { KIND_NAME, sumMoved, totalTraffic, trafficOf } from "$lib/vitals/traffic";
  import GlyphText from "./GlyphText.svelte";
  import Icon from "./Icon.svelte";
  import LoadingBar from "./LoadingBar.svelte";
  import Seg from "./Seg.svelte";
  import VitalsChart from "./VitalsChart.svelte";

  let {
    focus,
    repos,
    all,
    caches,
    onopensettings,
  }: {
    /** The stat that opened the panel. */
    focus: StatName;
    repos: { root: string; name: string }[];
    all: boolean;
    caches: Caches;
    onopensettings?: () => void;
  } = $props();

  const MB = 1024 * 1024;
  const MIN = 60_000;
  const RANGES = [
    { value: 2 * MIN, label: "2 min" },
    { value: 15 * MIN, label: "15 min" },
    { value: 60 * MIN, label: "1 h" },
  ];
  const COLUMNS = 112;
  const LANE_W = 338;
  const REPOS_SHOWN = 3;
  const CACHES_SHOWN = 5;

  let range = $state(15 * MIN);
  let cursor = $state<number | null>(null);

  const latest = $derived(vitalsFeed.latest);
  const to = $derived(latest?.at ?? 0);
  const span = $derived({ from: to - range, to });
  const samples = $derived(within(vitalsFeed.samples, span));
  const line = (read: Read) => lines(samples, read, span, COLUMNS);

  const readAt = $derived(cursor === null ? to : span.from + cursor * range);
  const shown = $derived(cursor === null ? latest : nearest(samples, readAt));

  const cpuLines = $derived(line((s) => s.cpu));
  const memoryLines = $derived(line(memoryOf));
  const downLines = $derived(line((s) => s.down));
  const upLines = $derived(line((s) => s.up));
  const memoryMax = $derived(memoryTop(peak(samples, memoryOf)));
  const speedMax = $derived(speedTop(peak(samples, (s) => Math.max(s.down, s.up))));

  const root = $derived(all ? null : (repos[0]?.root ?? null));
  const marks = $derived(latest ? marksOf(jobCenter.jobs, span, root) : []);
  const mark = $derived(markAt(marks, readAt));
  const rangeLabel = $derived(RANGES.find((r) => r.value === range)?.label);
  const when = $derived(cursor === null ? `now · last ${rangeLabel}` : agoText(to - readAt));
  const event = $derived(mark && (cursor !== null || mark.live) ? mark.name : cursor === null ? "hover to read back" : "");

  const mine = $derived(root === null ? null : trafficOf(vitalsFeed.traffic, root));
  const moved = $derived(mine ?? totalTraffic(vitalsFeed.traffic));
  const busiest = $derived(all ? vitalsFeed.traffic.filter((t) => sumMoved(t.month) > 0).slice(0, REPOS_SHOWN) : []);

  const nameOf = (path: string) => repos.find((r) => r.root === path)?.name ?? repoName(path);
  const movedText = (m: Moved) => `↓ ${formatBytes(m.down)} ↑ ${formatBytes(m.up)}`;
  const mb = (bytes: number) => Math.round(bytes / MB).toLocaleString("en-US");
  const speed = (bytes: number) => (bytes >= 0.05 * MB ? (bytes / MB).toFixed(1) : bytes > 0 ? "<0.1" : "0");

  const markBox = (m: { from: number; to: number }) => {
    const x = Math.max(0, (m.from - span.from) / range) * LANE_W;
    const width = Math.max(5, Math.min(1, (m.to - span.from) / range) * LANE_W - x);
    return { x: Math.min(x, LANE_W - width), width };
  };

  const one = $derived(caches.list?.[0]);
  const share = $derived(Math.min(1, (one?.previewBytes ?? 0) / PREVIEW_CACHE_MAX_BYTES));

  function follow(event: PointerEvent) {
    const box = (event.currentTarget as HTMLElement).getBoundingClientRect();
    cursor = Math.min(1, Math.max(0, (event.clientX - box.left) / box.width));
  }

  function step(event: KeyboardEvent) {
    const by = { ArrowLeft: -0.02, ArrowRight: 0.02, PageDown: -0.1, PageUp: 0.1 }[event.key];
    if (event.key === "Home") {
      cursor = 0;
    } else if (event.key === "End") {
      cursor = null;
    } else if (by !== undefined) {
      const next = (cursor ?? 1) + by;
      cursor = next >= 1 ? null : Math.max(0, next);
    } else {
      return;
    }
    event.preventDefault();
  }
</script>

<div class="panel">
  <div class="head">
    <b>Vitals</b>
    <span class="sp"></span>
    <Seg label="Range" options={RANGES} value={range} onpick={(v) => (range = v)} />
  </div>

  {#if vitalsFeed.error}
    <p class="err" role="alert">Can't read CPU, memory and network: {vitalsFeed.error}</p>
  {/if}

  <div class="charts" role="presentation" onpointermove={follow} onpointerleave={() => (cursor = null)}>
    <section class="row" class:on={focus === "cpu"} aria-label="CPU">
      <div class="t">
        <span class="nm">CPU</span><span class="d">0–100 %</span>
        <span class="val">{shown ? `${shown.cpu.toFixed(shown.cpu < 10 ? 1 : 0)} %` : "–"}</span>
      </div>
      <VitalsChart series={[{ lines: cpuLines, color: "heat" }]} max={100} height={44} {cursor} />
    </section>
    <section class="row" class:on={focus === "ram"} aria-label="Memory">
      <div class="t">
        <span class="nm">Memory</span>
        {#if shown}<span class="d">app {mb(shown.appBytes)} · window {mb(shown.viewBytes)} · git {mb(shown.gitBytes)}</span>{/if}
        <span class="val">{shown ? formatBytes(memoryOf(shown)) : "–"}</span>
      </div>
      <VitalsChart series={[{ lines: memoryLines, color: "var(--c-violet)" }]} max={memoryMax} height={36} {cursor} />
    </section>
    <section class="row" class:on={focus === "net"} aria-label="Network">
      <div class="t">
        <span class="nm">Network</span>
        <span class="d"><i class="key down"></i>down <i class="key up"></i>up · to {speedMax / MB} MB/s</span>
        <span class="val">{#if shown}<GlyphText text="↓ {speed(shown.down)} ↑ {speed(shown.up)} MB/s" />{:else}–{/if}</span>
      </div>
      <VitalsChart
        series={[
          { lines: downLines, color: "var(--c-blue)" },
          { lines: upLines, color: "var(--c-pink)" },
        ]}
        max={speedMax}
        height={36}
        {cursor}
      />
    </section>
    <div class="row">
      <div
        class="lane"
        role="slider"
        tabindex="0"
        aria-label="Read back"
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={Math.round((cursor ?? 1) * 100)}
        aria-valuetext={[when, shown && `CPU ${Math.round(shown.cpu)} %, ${formatBytes(memoryOf(shown))}`, mark?.name].filter(Boolean).join(", ")}
        onkeydown={step}
        onblur={() => (cursor = null)}
      >
        <svg viewBox="0 0 {LANE_W} 12" height="12" preserveAspectRatio="none" aria-hidden="true">
          <path d="M0,6H{LANE_W}" stroke="var(--line)" />
          {#each marks as m (m.id)}
            <rect {...markBox(m)} y="2" height="8" rx="2.5" fill={m.color} />
          {/each}
          {#if cursor !== null}<path d="M{cursor * LANE_W},0V12" stroke="var(--fg)" opacity=".55" />{/if}
        </svg>
      </div>
      <div class="when"><span>{cursor === null ? `${rangeLabel} ago` : when}</span><span class="cut" title={event}>{event}</span>{#if cursor === null}<span>now</span>{/if}</div>
    </div>
  </div>

  <hr />
  <div class="kv" class:on={focus === "net"}>
    <span>Moved today in {all ? "every" : "this"} repo</span><b><GlyphText text={movedText(moved.today)} /></b>
    {#if mine?.most}
      <span class="m">Most of it: {KIND_NAME[mine.most.kind]}</span><b class="m">{formatBytes(sumMoved(mine.most.moved))}</b>
    {/if}
    <span>Last 30 days</span><b><GlyphText text={movedText(moved.month)} /></b>
    {#each busiest as t (t.root)}
      <span class="m cut" title={t.root}>{t.root === null ? "gitgud's updates" : nameOf(t.root)}</span><b class="m">{formatBytes(sumMoved(t.month))}</b>
    {/each}
  </div>

  <hr />
  <section class="row caches" class:on={focus === "cache"} aria-label="Caches">
    <div class="t">
      <span class="nm">Caches</span>
      {#if caches.clearing}
        <span class="d"><LoadingBar label="Clearing…" /></span>
      {:else if caches.freed !== null}
        <span class="d ok"><Icon name="check" /> Freed {formatBytes(caches.freed)}</span>
      {:else if all}
        <span class="d">{plural(repos.length, "repo")} · {formatBytes(caches.disk)}</span>
      {:else}
        <span class="d">{Math.round(share * 100)} % of 1 GB</span>
      {/if}
      <button type="button" class="xs clear" class:bad={caches.total > 0} disabled={caches.total === 0 || caches.clearing !== null} onclick={() => caches.clearAll()}>
        {caches.total > 0 ? `${all ? "Clear all" : "Clear"} ${formatBytes(caches.total)}` : caches.freed === null ? "Clear" : "Cleared"}
      </button>
    </div>
    {#if !all}
      <div class="meter" aria-hidden="true"><i class:full={share > 0.9} style:width="{share * 100}%"></i></div>
    {/if}
    {#if focus === "cache"}
      <div class="kv list">
        {#if all}
          {#each caches.ranked.slice(0, CACHES_SHOWN) as c (c.root)}
            <span class="cut" title={c.root}>{nameOf(c.root)}</span>
            <b>{formatBytes(diskOf(c))}</b>
            <button
              type="button"
              class="xxs"
              disabled={diskOf(c) === 0 || caches.clearing !== null}
              aria-label="Clear {nameOf(c.root)}"
              onclick={() => caches.clear(c.root)}>{caches.clearing === c.root ? "…" : "Clear"}</button
            >
          {/each}
          {#if caches.ranked.length > CACHES_SHOWN}
            {@const rest = caches.ranked.slice(CACHES_SHOWN)}
            <span class="m">{rest.length} more</span><b class="m">{formatBytes(rest.reduce((n, c) => n + diskOf(c), 0))}</b><span></span>
          {/if}
          <span>Loaded in memory</span><b>{formatBytes(caches.memory)}</b><span></span>
        {:else}
          <span title="{plural(one?.previewModels ?? 0, 'model')} · {plural(one?.previewTextures ?? 0, 'texture')}">3D previews on disk</span>
          <b>{formatBytes(one?.previewBytes ?? 0)}</b>
          <span title="GUID index{one?.metaFiles ? `, ${one.metaFiles.toLocaleString('en-US')} .meta files` : ''}">Unity references</span>
          <b>{formatBytes(one?.unityBytes ?? 0)}</b>
          <span title="Models and materials kept for the 3D viewers">Loaded in memory</span><b>{formatBytes(caches.memory)}</b>
        {/if}
      </div>
      <p class="note">
        Rebuilt when needed. Not touched: LFS objects and git's commit&#8209;graph.
        {#if onopensettings}<button type="button" class="link" onclick={onopensettings}>More in Settings</button>{/if}
      </p>
    {/if}
    {#if caches.error}<p class="err" role="alert">{caches.error}</p>{/if}
  </section>
</div>

<style>
  .panel {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 9px;
  }
  .head,
  .t {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .head b {
    font: 600 13px var(--display);
  }
  .sp {
    flex: 1;
  }
  .charts {
    cursor: crosshair;
    touch-action: none;
  }
  .row {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 2px;
    padding: 3px 5px 4px;
    margin: 0 -5px;
    border-radius: 5px;
  }
  .row.on,
  .kv.on {
    background: var(--hover);
  }
  .nm {
    font-weight: 600;
  }
  .d {
    color: var(--muted);
    font-size: 11px;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .d.ok {
    color: var(--l2);
  }
  .val,
  .clear {
    margin-left: auto;
    flex: none;
  }
  .val {
    font: 600 12px var(--mono);
    font-variant-numeric: tabular-nums;
  }
  .key {
    display: inline-block;
    width: 9px;
    height: 3px;
    margin-right: 4px;
    border-radius: 2px;
    vertical-align: 3px;
  }
  .key.down {
    background: var(--c-blue);
  }
  .key.up {
    margin-left: 6px;
    background: var(--c-pink);
  }
  .lane {
    border-radius: 3px;
  }
  .lane svg {
    display: block;
    width: 100%;
  }
  .when {
    display: flex;
    justify-content: space-between;
    gap: 8px;
    font: 11px var(--mono);
    color: var(--muted);
    white-space: nowrap;
  }
  hr {
    width: auto;
    height: 1px;
    margin: 0 -12px;
    border: 0;
    background: var(--line);
  }
  .kv {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    gap: 3px 10px;
    align-items: baseline;
    padding: 3px 5px;
    margin: -3px -5px;
    border-radius: 5px;
  }
  .kv b {
    font: 600 11.5px var(--mono);
    font-variant-numeric: tabular-nums;
    text-align: right;
  }
  .m {
    color: var(--muted);
  }
  .list {
    padding: 0;
    margin: 4px 0 0;
  }
  .list:has(button) {
    grid-template-columns: minmax(0, 1fr) auto auto;
  }
  .meter {
    height: 5px;
    margin-top: 4px;
    border-radius: 3px;
    background: var(--line);
    overflow: hidden;
  }
  .meter i {
    display: block;
    height: 100%;
    border-radius: 3px;
    background: var(--l0);
  }
  .meter i.full {
    background: var(--l4);
  }
  .note,
  .err {
    margin: 4px 0 0;
    font-size: 11px;
    color: var(--muted);
  }
  .err {
    color: var(--bad-ink);
    overflow-wrap: anywhere;
  }
</style>
