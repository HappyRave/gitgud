<script lang="ts">
  import { PREVIEW_CACHE_MAX_BYTES } from "$lib/api";
  import { RepoComposition } from "$lib/composition/composition.svelte";
  import { languageSlices } from "$lib/composition/shares";
  import { dismissOnOutside } from "$lib/dismiss";
  import { grouped, menuPosition, menuUnder, type MenuItem, type OpenMenu } from "$lib/menu";
  import { prefs, setStat, STAT_NAMES, type StatName } from "$lib/prefs.svelte";
  import { getRepoProgress } from "$lib/repo/activity";
  import { formatBytes } from "$lib/text";
  import { Caches } from "$lib/vitals/caches.svelte";
  import { vitalsFeed } from "$lib/vitals/feed.svelte";
  import { cpuLevel, lines, memoryOf, peak, speedTop, within, type Read } from "$lib/vitals/series";
  import { sumMoved, totalTraffic, trafficOf } from "$lib/vitals/traffic";
  import CompositionCard from "./CompositionCard.svelte";
  import ContextMenu from "./ContextMenu.svelte";
  import LanguageBar from "./LanguageBar.svelte";
  import StatTrace from "./StatTrace.svelte";
  import VitalsPanel from "./VitalsPanel.svelte";

  type Repo = { root: string; name: string };
  let {
    repos,
    all = false,
    repoId = null,
    head = null,
    tucked = false,
    onopensettings,
    onactivity,
  }: {
    repos: Repo[];
    all?: boolean;
    /** The open repo whose languages show; none on the Library. */
    repoId?: number | null;
    /** Changes when HEAD may have moved. */
    head?: string | null;
    /** Folded away: the bar around it ran short. */
    tucked?: boolean;
    onopensettings?: () => void;
    onactivity?: <T>(label: string, run: () => Promise<T>) => Promise<T>;
  } = $props();
  const fallbackActivity = getRepoProgress().activity;

  const MB = 1024 * 1024;
  const COLUMNS = 20;
  /** The strip's traces: the last 20 samples, and 5 minutes for memory, which moves slowly. */
  const TRACE_MS = 38_000;
  const MEMORY_TRACE_MS = 5 * 60_000;
  const NAME: Record<StatName, string> = { lang: "Languages", cpu: "CPU", ram: "Memory", net: "Network", cache: "Caches" };
  const DRAWING: Record<StatName, string> = { lang: "Colour bar", cpu: "Graph", ram: "Graph", net: "Graph", cache: "Fill level" };

  let open = $state<StatName | null>(null);
  let menu = $state<OpenMenu | null>(null);
  let pop = $state<HTMLElement | null>(null);
  let opener: HTMLElement | null = null;

  const caches = new Caches(
    () => repos.map((r) => r.root),
    (label, run) => (onactivity ?? fallbackActivity)(label, run),
  );
  const composition = new RepoComposition(
    () => (all || prefs.stats.lang === "hidden" ? null : repoId),
    () => head,
  );

  const offered = $derived(STAT_NAMES.filter((name) => name !== "lang" || !all));
  const shows = $derived((name: StatName) => offered.includes(name) && prefs.stats[name] !== "hidden");
  const traced = $derived((name: StatName) => prefs.stats[name] === "trace");

  const made = $derived(composition.value);
  const topLanguage = $derived(made?.code.length ? languageSlices(made.code)[0] : null);
  const langShown = $derived(shows("lang") && (!!composition.error || !!made?.kinds.length || !!made?.missing));

  const latest = $derived(vitalsFeed.latest);
  const cpu = $derived(latest?.cpu ?? 0);
  const memory = $derived(latest ? memoryOf(latest) : 0);
  const memorySplit = $derived(
    latest ? `app ${formatBytes(latest.appBytes)} · window ${formatBytes(latest.viewBytes)} · git ${formatBytes(latest.gitBytes)}` : "",
  );
  const uploads = $derived(!!latest && latest.up > latest.down);
  const speed = $derived(latest ? Math.max(latest.up, latest.down) : 0);
  const today = $derived(sumMoved((all ? totalTraffic(vitalsFeed.traffic) : trafficOf(vitalsFeed.traffic, repos[0]?.root ?? "")).today));

  function trace(read: Read, ms: number) {
    const to = latest?.at ?? 0;
    const span = { from: to - ms, to };
    return { lines: lines(vitalsFeed.samples, read, span, COLUMNS), peak: peak(within(vitalsFeed.samples, span), read) };
  }
  const cpuTrace = $derived(trace((s) => s.cpu, TRACE_MS));
  const memoryTrace = $derived(trace(memoryOf, MEMORY_TRACE_MS));
  const netTrace = $derived(trace((s) => (uploads ? s.up : s.down), TRACE_MS));

  const fill = $derived(Math.min(1, caches.total / PREVIEW_CACHE_MAX_BYTES));
  const drumTop = $derived(13 - fill * 9.5);

  const nothing = $derived(!langShown && !offered.some((name) => name !== "lang" && shows(name)));
  const watching = $derived(shows("cpu") || shows("ram") || shows("net") || (open !== null && open !== "lang"));
  $effect(() => {
    if (watching) {
      return vitalsFeed.subscribe();
    }
  });

  function toggle(name: StatName, event: MouseEvent) {
    opener = event.currentTarget as HTMLElement;
    const vitalsWereOpen = open !== null && open !== "lang";
    open = open === name ? null : name;
    if (open !== null && open !== "lang" && !vitalsWereOpen) {
      caches.freed = null;
      void caches.load();
    }
  }

  function close() {
    if (pop?.contains(document.activeElement)) {
      opener?.focus();
    }
    open = null;
  }

  function menuItems(on: StatName | null): MenuItem[] {
    const drawing: MenuItem[] =
      on && shows(on)
        ? [{ label: DRAWING[on], checked: traced(on), run: () => setStat(on, traced(on) ? "plain" : "trace") }]
        : [];
    const which = offered.map((name) => ({
      label: NAME[name],
      checked: prefs.stats[name] !== "hidden",
      run: () => toggleShown(name),
    }));
    return grouped(drawing, which);
  }

  function toggleShown(name: StatName) {
    setStat(name, prefs.stats[name] === "hidden" ? "trace" : "hidden");
    if (open === name) {
      close();
    }
  }

  function onmenu(event: MouseEvent) {
    event.preventDefault();
    const on = ((event.target as Element).closest<HTMLElement>("[data-stat]")?.dataset.stat ?? null) as StatName | null;
    menu = { ...menuPosition(event), title: on ? NAME[on] : "Stats shown", items: menuItems(on) };
  }
</script>

{#snippet arrows(down: boolean, up: boolean)}
  <svg class="glyph" width="11" height="12" viewBox="0 0 11 12" fill="none" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <path d="M3 1.5v8.5M1 8l2 2 2-2" stroke={down ? "var(--c-blue)" : "currentColor"} />
    <path d="M8 10.5V2M6 4l2-2 2 2" stroke={up ? "var(--c-pink)" : "currentColor"} />
  </svg>
{/snippet}

<div
  class="stats tuck"
  class:tucked
  role="group"
  aria-label="Stats"
  data-testid="app-stats"
  {@attach dismissOnOutside(close, { active: () => open !== null && menu === null, stopEscape: true })}
>
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="pieces" oncontextmenu={onmenu}>
    {#if langShown}
      <button
        type="button"
        class="bare g lang tuck"
        class:on={open === "lang"}
        data-stat="lang"
        aria-haspopup="dialog"
        aria-expanded={open === "lang"}
        title="What this repo is made of"
        onclick={(e) => toggle("lang", e)}
      >
        {#if composition.error && !made}
          <span class="unread">Languages unread</span>
        {:else if !topLanguage || !made}
          Files
        {:else if traced("lang")}
          <LanguageBar code={made.code} text />
        {:else}
          <span>{topLanguage.name} <span class="n">{Math.round(topLanguage.percent)}%</span></span>
        {/if}
      </button>
    {/if}

    {#if vitalsFeed.error && (shows("cpu") || shows("ram") || shows("net"))}
      <span class="unread" role="alert" title={vitalsFeed.error}>CPU / RAM / network unavailable</span>
    {:else if latest}
      {#if shows("cpu")}
        <button
          type="button"
          class="bare g"
          class:on={open === "cpu"}
          data-stat="cpu"
          aria-haspopup="dialog"
          aria-expanded={open === "cpu"}
          title="gitgud's CPU, as a share of the whole machine"
          onclick={(e) => toggle("cpu", e)}
        >
          <span class="k">CPU</span>
          {#if traced("cpu")}<span class="trace tuck"><StatTrace lines={cpuTrace.lines} max={100} live={cpu > 20} /></span>{/if}
          <span class="n w-cpu {cpuLevel(cpu)}">{Math.round(cpu)}%</span>
        </button>
      {/if}
      {#if shows("ram")}
        <button
          type="button"
          class="bare g ram tuck"
          class:on={open === "ram"}
          data-stat="ram"
          aria-haspopup="dialog"
          aria-expanded={open === "ram"}
          title={memorySplit}
          onclick={(e) => toggle("ram", e)}
        >
          <span class="k">RAM</span>
          {#if traced("ram")}
            <span class="trace tuck"><StatTrace lines={memoryTrace.lines} max={Math.max(700 * MB, memoryTrace.peak * 1.15)} color="var(--c-violet)" /></span>
          {/if}
          <span class="n w-ram">{formatBytes(memory)}</span>
        </button>
      {/if}
      {#if shows("net")}
        <button
          type="button"
          class="bare g net"
          class:plain={!traced("net")}
          class:on={open === "net"}
          data-stat="net"
          aria-haspopup="dialog"
          aria-expanded={open === "net"}
          title="What gitgud downloads and uploads"
          onclick={(e) => toggle("net", e)}
        >
          {@render arrows(latest.down > 0, latest.up > 0)}
          {#if speed > 0}
            {#if traced("net")}
              <span class="trace tuck">
                <StatTrace lines={netTrace.lines} max={speedTop(netTrace.peak * 1.1)} color={uploads ? "var(--c-pink)" : "var(--c-blue)"} live />
              </span>
            {/if}
            <span class="n">{formatBytes(speed)}/s</span>
          {:else}
            <span class="n dim">{formatBytes(today)} today</span>
          {/if}
        </button>
      {/if}
    {/if}

    {#if shows("cache")}
      <button
        type="button"
        class="bare g cache tuck"
        class:on={open === "cache"}
        data-stat="cache"
        aria-haspopup="dialog"
        aria-expanded={open === "cache"}
        title={all ? "gitgud's caches in every repo" : "gitgud's caches for this repo"}
        onclick={(e) => toggle("cache", e)}
      >
        <svg class="glyph" width="12" height="13" viewBox="0 0 16 17" aria-hidden="true">
          {#if traced("cache") && !all}
            <path
              d="M2.5 {drumTop}V13c0 1.2 2.5 2.2 5.5 2.2s5.5-1 5.5-2.2V{drumTop}z"
              fill={fill > 0.9 ? "var(--l4)" : "var(--l0)"}
              opacity=".6"
            />
          {/if}
          <g fill="none" stroke="currentColor" stroke-width="1.4">
            <ellipse cx="8" cy="3.5" rx="5.5" ry="2" />
            <path d="M2.5 3.5V13c0 1.2 2.5 2.2 5.5 2.2s5.5-1 5.5-2.2V3.5" />
          </g>
        </svg>
        <span class="n w-ram" class:dim={caches.total === 0}>{caches.list ? formatBytes(caches.total) : "…"}</span>
      </button>
    {/if}

    {#if nothing}
      <button
        type="button"
        class="bare g"
        aria-haspopup="menu"
        aria-label="Choose stats"
        title="Choose stats"
        onclick={(e) => (menu = { ...menuUnder(e), title: "Stats shown", items: menuItems(null) })}
      >
        <svg class="glyph" width="13" height="11" viewBox="0 0 13 11" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round" stroke-linecap="round" aria-hidden="true">
          <path d="M1 6.5H3.5L5 2L7.5 9L9 5.5H12" />
        </svg>
      </button>
    {/if}
  </div>

  {#if open === "lang" && repoId !== null}
    <div class="pop made" role="dialog" aria-label="What {repos[0]?.name} is made of" bind:this={pop}>
      <CompositionCard name={repos[0]?.name ?? ""} {repoId} {composition} />
    </div>
  {:else if open !== null && open !== "lang"}
    <div class="pop" role="dialog" aria-label="Vitals" bind:this={pop}>
      <VitalsPanel focus={open} {repos} {all} {caches} onopensettings={onopensettings && (() => { close(); onopensettings(); })} />
    </div>
  {/if}
</div>

{#if menu}
  <div class="menu"><ContextMenu {...menu} up onclose={() => (menu = null)} /></div>
{/if}

<style>
  .stats,
  .pieces {
    display: flex;
    align-items: center;
    flex: none;
  }
  .stats {
    margin-right: -6px;
  }
  .pieces {
    gap: 2px;
  }
  .g {
    display: inline-flex;
    align-items: center;
    flex: none;
    gap: 5px;
    height: 20px;
    padding: 0 6px;
    border-radius: 4px;
    color: var(--muted);
    font: 11.5px var(--body);
    cursor: default;
  }
  .g:hover,
  .g.on {
    background: var(--hover);
  }
  .k {
    font: 600 10px var(--mono);
    letter-spacing: 0.04em;
  }
  .n {
    display: inline-block;
    font: 11.5px var(--mono);
    color: var(--fg);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  .n.dim {
    color: var(--muted);
  }
  .n.hot {
    color: var(--l4);
  }
  .n.burn {
    color: var(--l1);
  }
  /* Fixed widths: a number that grows a digit moves nothing beside it. */
  .w-cpu {
    width: 4ch;
    text-align: right;
  }
  .w-ram {
    width: 7ch;
    text-align: right;
  }
  .net {
    width: 124px;
  }
  .net.plain {
    width: 112px;
  }
  .glyph {
    display: block;
    flex: none;
  }
  .unread {
    color: var(--bad-ink);
  }
  .pop {
    position: fixed;
    right: 8px;
    bottom: 30px;
    z-index: var(--z-toast);
    box-sizing: border-box;
    width: 364px;
    max-width: calc(100vw - 16px);
    max-height: calc(100vh - 80px);
    overflow-y: auto;
    padding: 11px 12px;
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 8px;
    box-shadow: var(--shadow-pop);
    color: var(--fg);
    font: 12px/1.4 var(--body);
    white-space: normal;
  }
  .pop.made {
    width: 346px;
  }
  .menu {
    display: contents;
    color: var(--fg);
    font-size: 12.5px;
  }
  @container (max-width: 860px) {
    .ram > .trace,
    .lang > :global(.top) {
      width: 0;
      margin-left: -5px;
      overflow: hidden;
      opacity: 0;
      visibility: hidden;
    }
  }
  @container (max-width: 700px) {
    .trace {
      width: 0;
      margin-left: -5px;
      opacity: 0;
      visibility: hidden;
    }
    .lang {
      width: 0;
      padding-inline: 0;
      margin-left: -2px;
      opacity: 0;
      visibility: hidden;
    }
  }
  @container (max-width: 560px) {
    .ram,
    .cache {
      width: 0;
      padding-inline: 0;
      margin-left: -2px;
      opacity: 0;
      visibility: hidden;
    }
  }
</style>
