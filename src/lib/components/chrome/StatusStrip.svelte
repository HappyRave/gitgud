<script lang="ts">
  import { gitInfo, type Overlap } from "$lib/api";
  import AppStatsBar from "$lib/components/chrome/AppStatsBar.svelte";
  import Icon from "$lib/components/chrome/Icon.svelte";
  import GlyphText from "$lib/components/chrome/GlyphText.svelte";
  import LoadingBar from "$lib/components/chrome/LoadingBar.svelte";
  import JobIndicator from "$lib/components/jobs/JobIndicator.svelte";
  import JobsButton from "$lib/components/jobs/JobsButton.svelte";
  import { jobCenter } from "$lib/jobs/center.svelte";
  import { Shown } from "$lib/jobs/shown.svelte";
  import { isLive, stripView } from "$lib/jobs/strip";
  import { stripLabel } from "$lib/overlap/radar";
  import { repoName } from "$lib/text";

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
  // bottom-left, while an idle strip or pinned failure (shown in the toolbar) slides away.
  const idle = $derived(!jobs.value && !busy && !notice);
  const failedOnly = $derived(jobs.value?.lead.state === "failed" && !busy && !notice);
</script>

<div class="slot">
<!-- Too narrow, it first drops the radar's branches, then the fetch time, the upstream's name, the app stats, the rest of that line. -->
<footer class="strip" class:idle class:failed-only={failedOnly}>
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
    container-type: inline-size;
    transition: height var(--fold);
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
  .strip [role="status"] {
    color: var(--fg);
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .strip .muted {
    width: auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    opacity: 1;
    visibility: visible;
    transition:
      width var(--fold),
      margin var(--fold),
      opacity var(--fold),
      visibility 0s;
  }
  .on,
  .fetched,
  .upstream {
    display: inline-block;
    vertical-align: bottom;
    white-space: pre;
    overflow-x: clip;
    width: auto;
    opacity: 1;
    visibility: visible;
    transition:
      width var(--fold),
      opacity var(--fold),
      visibility 0s;
  }
  .strip > :global(.stats) {
    width: auto;
    overflow-x: clip;
    opacity: 1;
    visibility: visible;
    transition:
      width var(--fold),
      margin var(--fold),
      opacity var(--fold),
      visibility 0s;
  }
  .radar {
    flex: none;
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
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  @container (max-width: 860px) {
    .on {
      width: 0;
      opacity: 0;
      visibility: hidden;
      transition:
        width var(--fold),
        opacity var(--fold),
        visibility 0s var(--fold);
    }
  }
  @container (max-width: 760px) {
    .fetched {
      width: 0;
      opacity: 0;
      visibility: hidden;
      transition:
        width var(--fold),
        opacity var(--fold),
        visibility 0s var(--fold);
    }
  }
  @container (max-width: 640px) {
    .upstream {
      width: 0;
      opacity: 0;
      visibility: hidden;
      transition:
        width var(--fold),
        opacity var(--fold),
        visibility 0s var(--fold);
    }
  }
  @container (max-width: 540px) {
    .strip > :global(.stats) {
      width: 0;
      margin-left: -14px;
      opacity: 0;
      visibility: hidden;
      pointer-events: none;
      transition:
        width var(--fold),
        margin var(--fold),
        opacity var(--fold),
        visibility 0s var(--fold);
    }
  }
  @container (max-width: 380px) {
    .strip .muted {
      width: 0;
      margin-right: -14px;
      opacity: 0;
      visibility: hidden;
      pointer-events: none;
      transition:
        width var(--fold),
        margin var(--fold),
        opacity var(--fold),
        visibility 0s var(--fold);
    }
  }
  @media (max-height: 479px) {
    .slot {
      height: 0;
    }
    .strip {
      left: 8px;
      bottom: 8px;
      width: fit-content;
      max-width: calc(100% - 16px);
      border: 1px solid var(--line);
      border-radius: 6px;
      box-shadow: var(--shadow-pop);
    }
    .strip.idle,
    .strip.failed-only {
      transform: translateY(calc(100% + 12px));
      box-shadow: none;
    }
    .sp {
      display: none;
    }
    .strip > :global(.stats) {
      width: 0;
      margin-left: -14px;
      opacity: 0;
      visibility: hidden;
      pointer-events: none;
      transition:
        width var(--fold),
        margin var(--fold),
        opacity var(--fold),
        visibility 0s var(--fold);
    }
  }
</style>
