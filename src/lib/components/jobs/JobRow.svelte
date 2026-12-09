<script lang="ts">
  import type { Job } from "$lib/api";
  import Icon from "$lib/components/Icon.svelte";
  import { clock, duration, jobIcon, jobLine } from "$lib/jobs/strip";
  import { taskFraction } from "$lib/taskProgress";
  import { repoName } from "$lib/text";

  let { job, selected, now, onselect }: { job: Job; selected: boolean; now: number; onselect: () => void } = $props();

  const fill = $derived(
    job.state === "running" ? taskFraction(job.progress) : job.state === "queued" ? null : 1,
  );
  const when = $derived(
    job.state === "running" && job.startedAt !== null
      ? clock(now - job.startedAt)
      : job.endedAt !== null && job.startedAt !== null
        ? duration(job.endedAt - job.startedAt)
        : "",
  );
</script>

<button
  type="button"
  class="job {job.state}"
  class:sel={selected}
  class:quiet={job.background}
  aria-current={selected}
  onclick={onselect}
>
  <Icon name={jobIcon(job)} />
  <span class="t1">
    {#if job.root}<b>{repoName(job.root)}</b>{/if}
    <span class="title">{job.title}</span>
    {#if job.background}<span class="auto">auto</span>{/if}
  </span>
  <span class="rt">{when}</span>
  <span class="t2">
    <span class="bar" class:job-sweep={fill === null && job.state === "running"} class:job-queued={job.state === "queued"}>{#if fill !== null}<i style:width="{Math.round(fill * 100)}%"></i>{/if}</span>
    <span class="tx">{job.state === "running" ? (job.progress?.phase ?? "Starting…") : jobLine(job).slice(job.title.length).replace(/^ (· )?/, "")}</span>
  </span>
</button>

<style>
  .job {
    all: unset;
    display: grid;
    box-sizing: border-box;
    width: 100%;
    grid-template-columns: 14px minmax(0, 1fr) auto;
    column-gap: 8px;
    row-gap: 3px;
    padding: 6px 10px;
    border-left: 2px solid transparent;
    cursor: pointer;
    font-size: 12px;
  }
  .job:hover {
    background: var(--hover);
  }
  .job.sel {
    background: var(--sel);
    border-left-color: var(--l0);
  }
  .job > :global(.icon) {
    grid-row: 1 / 3;
    margin-top: 2px;
    color: var(--muted);
  }
  .job.failed > :global(.icon) {
    color: var(--bad-ink);
  }
  .job.done > :global(.icon) {
    color: var(--add-ink);
  }
  .t1 {
    display: flex;
    gap: 6px;
    align-items: baseline;
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
  }
  .title {
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .auto {
    font: 10px var(--mono);
    color: var(--muted);
    border: 1px solid var(--line);
    border-radius: 3px;
    padding: 0 4px;
  }
  .rt {
    font: 11px var(--mono);
    color: var(--muted);
    font-variant-numeric: tabular-nums;
  }
  .t2 {
    grid-column: 2 / 4;
    display: grid;
    grid-template-columns: 96px minmax(0, 1fr);
    gap: 8px;
    align-items: center;
  }
  .tx {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--muted);
    font-size: 11.5px;
    font-variant-numeric: tabular-nums;
  }
  .failed .tx {
    color: var(--bad-ink);
  }
  /* Muted by colour, never opacity: text under opacity loses ClearType and looks soft. */
  .quiet .t1,
  .quiet .t1 b {
    color: var(--muted);
  }
  .quiet .bar {
    --sweep: var(--muted);
  }
  .quiet .bar i {
    background: var(--muted);
  }
  .bar {
    display: block;
    height: 4px;
    border-radius: 2px;
    background-color: var(--line);
    overflow: hidden;
  }
  .bar i {
    display: block;
    height: 100%;
    background: var(--l0);
  }
  .done .bar i {
    background: var(--add-ink);
  }
  .failed .bar i {
    background: var(--bad-ink);
  }
  .cancelled .bar i {
    background: transparent;
  }
</style>
