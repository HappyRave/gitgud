<script lang="ts">
  import { gitInfo, type Overlap } from "$lib/api";
  import AppStatsBar from "$lib/components/AppStatsBar.svelte";
  import Icon from "$lib/components/Icon.svelte";
  import GlyphText from "$lib/components/GlyphText.svelte";
  import LoadingBar from "$lib/components/LoadingBar.svelte";
  import JobIndicator from "$lib/components/jobs/JobIndicator.svelte";
  import JobsButton from "$lib/components/jobs/JobsButton.svelte";
  import { jobCenter } from "$lib/jobs/center.svelte";
  import { Shown } from "$lib/jobs/shown.svelte";
  import { isLive, stripView } from "$lib/jobs/strip";
  import { fitPieces } from "$lib/fitPieces";
  import { stripLabel } from "$lib/overlap/radar";
  import { repoName } from "$lib/text";
  import { ReactiveHold } from "$lib/hold.svelte";
  import { FLOAT_STRIP_BELOW } from "$lib/windowFit";
  import { windowSize } from "$lib/windowSize.svelte";

  let {
    repoId,
    root,
    busy,
    working,
    notice,
    upstreamLine,
    radar,
    active,
    git,
    onopensettings,
  }: {
    repoId: number | null;
    root: string | null;
    /** Work that isn't a job: opening, re-sorting or refreshing the repo. */
    busy: boolean;
    working: string;
    notice: string | null;
    upstreamLine: { state: string; upstream: string; fetched: string } | null;
    radar: Overlap | null;
    active: boolean;
    git: ReturnType<typeof gitInfo>;
    onopensettings?: () => void;
  } = $props();

  const radarLabel = $derived(stripLabel(radar));
  const jobs = new Shown(() => (active ? stripView(jobCenter.jobs, repoId) : null));

  // R14: a short window gives the strip's row back; a running task or a notice floats over the
  // bottom-left. R15: the row closes, the bar shrinks into the pill and slides away while idle.
  const float = new ReactiveHold(FLOAT_STRIP_BELOW, () => windowSize.height);
  const floating = $derived(float.value);
  // Floating, a pinned failure would cover the pane for good: the toolbar holds it instead.
  const idle = $derived((!jobs.value || (floating && jobs.value.lead.state === "failed")) && !busy && !notice);
</script>

<div class="slot" class:floating>
<!-- Too narrow, it first drops the radar's branches, then the fetch time, the upstream's name, the app stats, the rest of that line. -->
<footer class="strip" class:idle class:no-stats={floating} {@attach fitPieces(5, 16)}>
  {#if jobs.value}
    <JobIndicator view={jobs.value} />
  {:else}
    <JobsButton />
  {/if}
  {#if busy}
    {#if jobs.value}
      <span class="chip-busy" title={working}>· {working}</span>
    {:else}
      <LoadingBar label={working} />
    {/if}
  {:else if jobs.value && isLive(jobs.value.lead)}
    <!-- What runs now is the news: the last notice would read as its result. -->
  {:else if notice}
    <span role="status">{notice}</span>
  {:else if upstreamLine}
    <span class="muted" title="{upstreamLine.state}{upstreamLine.upstream}{upstreamLine.fetched}"
      ><Icon name="dot" /> <GlyphText text={upstreamLine.state} /><span class="upstream">{upstreamLine.upstream}</span><span class="fetched">{upstreamLine.fetched}</span></span
    >
    {#if radarLabel}
      <span class="radar {radarLabel.risk}" title="Overlap radar: files you changed that also changed on the remote">
        {radarLabel.risk === "wontMerge" ? "!" : "~"}
        {#each radarLabel.parts as part, i (part.on)}{i ? " · " : ""}{part.what}<span class="on">{part.on}</span>{/each}
      </span>
    {/if}
  {:else if root}
    <span class="muted">{root}</span>
  {/if}
  <span class="sp"></span>
  {#if active}
    {#await git catch err}
      <span role="alert" class="bad">{err}</span>
    {/await}
    {#if root}
      <AppStatsBar repos={[{ root, name: repoName(root) }]} {onopensettings} />
    {/if}
  {/if}
</footer>
</div>

<style>
  .slot {
    position: relative;
    flex: none;
    height: 24px;
    z-index: var(--z-strip);
    transition: height var(--fold);
  }
  .slot.floating {
    height: 0;
  }
  .strip {
    position: absolute;
    left: 0;
    bottom: 0;
    width: 100%;
    max-width: 100%;
    display: flex;
    align-items: center;
    gap: 14px;
    height: 24px;
    padding: 0 10px;
    background: var(--panel);
    border-top: 1px solid var(--line);
    border-radius: 0;
    color: var(--muted);
    font-size: 11.5px;
    white-space: nowrap;
    overflow: hidden;
    transition:
      left var(--fold),
      bottom var(--fold),
      width var(--fold),
      max-width var(--fold),
      border-radius var(--fold),
      box-shadow var(--fold),
      transform var(--fold);
  }
  .floating .strip {
    left: 8px;
    bottom: 8px;
    width: fit-content;
    max-width: calc(100% - 16px);
    border: 1px solid var(--line);
    border-radius: 6px;
    box-shadow: var(--shadow-pop);
  }
  .floating .strip.idle {
    transform: translateY(calc(100% + 12px));
    box-shadow: none;
  }
  .floating .sp {
    flex: 0;
  }
  .strip > :global(.stats) {
    width: auto;
    overflow: hidden;
    transition:
      width var(--fold),
      opacity var(--fold);
  }
  .strip.no-stats > :global(.stats),
  .strip:global([data-fit~="4"]) > :global(.stats) {
    --gone: 1;
    width: 0;
    opacity: 0;
  }
  .strip:global([data-fit~="1"]) .on,
  .strip:global([data-fit~="2"]) .fetched,
  .strip:global([data-fit~="3"]) .upstream,
  .strip:global([data-fit~="5"]) .muted {
    display: none;
  }
  .strip [role="status"] {
    color: var(--fg);
  }
  .strip .muted {
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .radar {
    font: 600 10.5px var(--mono);
    padding: 1px 7px;
    border-radius: 9px;
    background: var(--warn);
    color: var(--warn-ink);
  }
  .radar.wontMerge {
    background: var(--bad);
    color: var(--bad-ink);
  }
  .chip-busy {
    color: var(--muted);
    overflow: hidden;
    text-overflow: ellipsis;
  }
</style>
