<script lang="ts">
  import { capFit, snapTop } from "$lib/capFit";
  import Icon from "$lib/components/Icon.svelte";
  import { jobCenter } from "$lib/jobs/center.svelte";
  import { jobIcon, jobLine, percentText, type StripView } from "$lib/jobs/strip";

  let { view }: { view: StripView } = $props();

  const lead = $derived(view.lead);
  const line = $derived(jobLine(lead));
</script>

<button
  type="button"
  class="ind"
  {@attach capFit(20)}
  {@attach snapTop}
  class:on={jobCenter.open}
  class:failed={lead.state === "failed"}
  class:quiet={lead.background}
  title="{line} · Jobs (Ctrl+J)"
  aria-label="Jobs: {line}"
  aria-expanded={jobCenter.open}
  onclick={() => jobCenter.toggle()}
>
  <Icon name={jobIcon(lead)} />
  {#if lead.state === "failed"}
    <span class="lbl">{lead.title} failed</span>
    {#if view.others > 0}<span class="more bad">+{view.others}</span>{/if}
    <span class="show">Show</span>
  {:else}
    <span class="stack" aria-hidden="true">
      {#each view.bars as bar, i (i)}
        <span class="bar" class:job-sweep={bar === null}>{#if bar !== null}<i style:width="{Math.round(bar * 100)}%"></i>{/if}</span>
      {:else}
        <span class="bar" class:job-queued={lead.state === "queued"}></span>
      {/each}
    </span>
    <span class="pct">{percentText(lead)}</span>
    <span class="lbl">{line}</span>
    <span class="more" class:bad={view.failed} class:none={view.others === 0 && !view.failed}>
      {view.others > 0 ? `+${view.others}` : ""}{view.failed ? " !" : ""}
    </span>
  {/if}
</button>

<style>
  /* Every column has a fixed width: only the line's text changes, cut inside its own cell. */
  .ind {
    all: unset;
    display: grid;
    grid-template-columns: 11px 96px 34px min(250px, 28vw) 38px;
    column-gap: 7px;
    align-items: center;
    height: 20px;
    padding: 0 6px;
    margin-left: -6px;
    border-radius: 4px;
    color: var(--fg);
    cursor: pointer;
    white-space: nowrap;
  }
  .ind:hover,
  .ind.on {
    background: var(--hover);
  }
  .ind > :global(.icon) {
    color: var(--muted);
  }
  .ind.failed > :global(.icon) {
    color: var(--bad-ink);
  }
  .stack {
    display: grid;
    gap: 2px;
    align-content: center;
    height: 14px;
  }
  .bar {
    display: block;
    height: 3px;
    border-radius: 2px;
    background-color: var(--line);
    overflow: hidden;
  }
  .bar:first-child {
    height: 4px;
  }
  .bar i {
    display: block;
    height: 100%;
    border-radius: 2px;
    background: var(--l0);
  }
  .quiet .bar:first-child {
    --sweep: var(--muted);
  }
  .quiet .bar:first-child i {
    background: var(--muted);
  }
  .failed {
    grid-template-columns: 11px auto;
    grid-auto-flow: column;
    flex: none;
  }
  .show {
    text-decoration: underline;
    text-underline-offset: 2px;
  }
  .pct {
    font: 11px var(--mono);
    font-variant-numeric: tabular-nums;
    text-align: right;
  }
  .lbl {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    font-variant-numeric: tabular-nums;
  }
  .quiet .lbl {
    color: var(--muted);
  }
  .failed .lbl {
    color: var(--bad-ink);
  }
  .more {
    justify-self: end;
    font: 600 10.5px var(--mono);
    padding: 0 6px;
    height: 16px;
    line-height: 16px;
    border-radius: 8px;
    background: var(--line);
  }
  .more.bad {
    background: var(--bad);
    color: var(--bad-ink);
  }
  .more.none {
    visibility: hidden;
  }
</style>
