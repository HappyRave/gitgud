<script lang="ts">
  import { onDestroy } from "svelte";
  import type { JobDetail } from "$lib/api";
  import Icon from "$lib/components/chrome/Icon.svelte";
  import Splitter from "$lib/components/chrome/Splitter.svelte";
  import { DETAIL_EVERY_MS, jobCenter } from "$lib/jobs/center.svelte";
  import { duration, isLive, jobLine } from "$lib/jobs/strip";
  import { prefs, setPaneSize } from "$lib/prefs.svelte";
  import { formatBytes, plural, repoName } from "$lib/text";
  import JobRow from "./JobRow.svelte";

  const DEFAULT_HEIGHT = 260;
  const MIN_HEIGHT = 140;
  const COPIED_MS = 1500;

  let tab = $state<"steps" | "files" | "log">("log");
  let detail = $state.raw<JobDetail | null>(null);
  let detailError = $state<string | null>(null);
  /** The job whose log was just copied, until its button says "Copy log" again. */
  let copied = $state<number | null>(null);
  let actionError = $state<string | null>(null);
  let copiedTimer: ReturnType<typeof setTimeout> | undefined;
  let now = $state(Date.now());
  let logEl = $state<HTMLElement | null>(null);
  let follow = $state(true);
  let drawerEl = $state<HTMLElement | null>(null);
  let cancelling = $state<number | null>(null);

  const height = $derived(prefs.panes.jobsHeight ?? DEFAULT_HEIGHT);
  const job = $derived(jobCenter.get(jobCenter.selected));
  /** The detail once it is the selected job's: the last job's log never shows under this one's name. */
  const shown = $derived(detail && detail.job.id === job?.id ? detail : null);
  const endedCount = $derived(jobCenter.jobs.filter((j) => !isLive(j)).length);

  function clamp(px: number): number {
    const max = Math.max(MIN_HEIGHT, window.innerHeight - 160);
    return Math.min(max, Math.max(MIN_HEIGHT, Math.round(px)));
  }

  const anyLive = $derived(jobCenter.live.length > 0);

  $effect(() => {
    if (!anyLive) {
      return;
    }
    now = Date.now();
    const t = setInterval(() => (now = Date.now()), 1000);
    return () => clearInterval(t);
  });

  // The selected job's files and log: read when it changes, and every half second while it runs.
  const jobState = $derived(job?.state);

  $effect(() => {
    const id = jobCenter.selected;
    const live = jobState === "queued" || jobState === "running";
    if (id === null) {
      detail = null;
      return;
    }
    let stale = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const read = async () => {
      try {
        const d = await jobCenter.detail(id);
        if (!stale) {
          detail = d;
          detailError = d ? null : "gitgud no longer has this job's details.";
        }
      } catch (err) {
        if (!stale) {
          detailError = String(err);
        }
      }
      if (!stale && live) {
        timer = setTimeout(() => void read(), DETAIL_EVERY_MS);
      }
    };
    detailError = null;
    void read();
    return () => {
      stale = true;
      clearTimeout(timer);
    };
  });

  $effect(() => {
    void shown?.log.length;
    void shown?.logDropped;
    void shown?.log[shown.log.length - 1]?.at;
    if (follow && logEl) {
      logEl.scrollTop = logEl.scrollHeight;
    }
  });

  function onLogScroll() {
    if (logEl) {
      follow = logEl.scrollHeight - logEl.scrollTop - logEl.clientHeight < 24;
    }
  }

  async function cancel(id: number) {
    cancelling = id;
    actionError = null;
    try {
      await jobCenter.cancel(id);
    } catch (err) {
      actionError = `Can't cancel: ${err}`;
    } finally {
      cancelling = null;
    }
  }

  function copyLog() {
    if (!shown) {
      return;
    }
    const id = shown.job.id;
    const text = shown.log.map((l) => (l.kind === "command" ? `$ ${l.text}` : l.text)).join("\n");
    actionError = null;
    navigator.clipboard.writeText(text).then(
      () => {
        copied = id;
        clearTimeout(copiedTimer);
        copiedTimer = setTimeout(() => (copied = null), COPIED_MS);
      },
      (err) => (actionError = `Can't copy the log: ${err}`),
    );
  }

  onDestroy(() => clearTimeout(copiedTimer));

  function onkeydown(event: KeyboardEvent) {
    if (event.key === "Escape") {
      event.stopPropagation();
      jobCenter.toggle(false);
    }
  }

  const timeFmt = new Intl.DateTimeFormat([], { hour: "2-digit", minute: "2-digit", second: "2-digit" });
  const time = (ms: number) => timeFmt.format(ms);
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<section class="drawer" bind:this={drawerEl} style:height="{height}px" aria-label="Jobs" {onkeydown}>
  <Splitter
    orientation="horizontal"
    label="Resize jobs"
    class="jobs-split"
    measure={() => drawerEl?.offsetHeight || height}
    onmove={(from, d) => setPaneSize("jobsHeight", clamp(from - d))}
    onreset={() => setPaneSize("jobsHeight", null)}
  />
  <div class="panes">
    <div class="list">
      <header>
        <b>Jobs</b>
        <span class="count">{jobCenter.live.length} live</span>
        <span class="sp"></span>
        {#if endedCount}
          <button class="bare link" onclick={() => jobCenter.dismiss()}>Clear finished</button>
        {/if}
      </header>
      <div class="rows" role="list">
        {#each jobCenter.jobs as j (j.id)}
          <JobRow job={j} selected={j.id === jobCenter.selected} {now} onselect={() => (jobCenter.selected = j.id)} />
        {:else}
          <p class="empty">Nothing yet. Fetches, pulls, pushes, LFS downloads and every write show here.</p>
        {/each}
      </div>
    </div>
    <div class="detail">
      {#if job}
        <header>
          <span class="head">
            {#if job.root}<b>{repoName(job.root)}</b>{/if}
            <span class="title">{job.title}</span>
            <span class="state {job.state}">{job.state}</span>
            {#if job.waiting}<span class="muted">· {job.waiting}</span>{/if}
          </span>
          <span class="seg" role="tablist">
            <button role="tab" aria-selected={tab === "steps"} class="xs" class:on={tab === "steps"} onclick={() => (tab = "steps")}>Steps</button>
            <button role="tab" aria-selected={tab === "files"} class="xs" class:on={tab === "files"} onclick={() => (tab = "files")}>
              Files{shown?.files.length ? ` ${shown.files.length}` : ""}
            </button>
            <button role="tab" aria-selected={tab === "log"} class="xs" class:on={tab === "log"} onclick={() => (tab = "log")}>Log</button>
          </span>
          {#if shown?.log.length}
            <button class="bare link copy" onclick={copyLog}>{copied === job.id ? "Copied" : "Copy log"}</button>
          {/if}
          {#if isLive(job) && job.cancellable}
            <button class="bare link" disabled={cancelling === job.id} onclick={() => cancel(job.id)}>
              {cancelling === job.id ? "Cancelling…" : "Cancel"}
            </button>
          {:else if !isLive(job)}
            <button class="bare link" onclick={() => jobCenter.dismiss([job.id])}>Dismiss</button>
          {/if}
          <button class="ghost icon xs" aria-label="Close jobs" title="Close (Esc)" onclick={() => jobCenter.toggle(false)}>
            <Icon name="close" />
          </button>
        </header>
        {#if job.state === "failed" && job.error}
          <p class="err" role="alert">{jobLine(job)}</p>
        {/if}
        {#if actionError}
          <p class="err" role="alert">{actionError}</p>
        {/if}
        <div class="body">
          {#if !shown && tab !== "steps"}
            <p class="empty" role={detailError ? "alert" : undefined}>{detailError ?? "Loading…"}</p>
          {:else if tab === "steps"}
            {#if job.steps.length}
              <ol class="steps">
                {#each job.steps as step (step.name)}
                  <li class={step.state}>
                    <span class="dot"></span>
                    <span>{step.name}</span>
                    <span class="ms">{step.ms !== null ? duration(step.ms) : step.state === "running" ? "…" : ""}</span>
                  </li>
                {/each}
              </ol>
            {:else}
              <p class="empty">One step: {job.title}.</p>
            {/if}
          {:else if tab === "files"}
            {#if shown?.files.length}
              <div class="files">
                {#each shown.files as f (f.path)}
                  <span class="path" title={f.path}>{f.path}</span>
                  <span class="meter"><i style:width="{f.total ? Math.round((f.done / f.total) * 100) : 0}%"></i></span>
                  <span class="size">{f.total ? formatBytes(f.total) : ""}</span>
                {/each}
              </div>
            {:else}
              <p class="empty">No files counted for this job.</p>
            {/if}
          {:else}
            <div class="log" bind:this={logEl} onscroll={onLogScroll}>
              {#if shown?.logDropped}
                <div class="dropped">… {plural(shown.logDropped, "earlier line")}</div>
              {/if}
              {#each shown?.log ?? [] as line, i (i)}
                <div class="ln {line.kind}"><span class="at">{time(line.at)}</span><span>{line.kind === "command" ? "$ " : ""}{line.text}</span></div>
              {:else}
                <p class="empty">No output yet.</p>
              {/each}
            </div>
          {/if}
        </div>
      {:else}
        <p class="empty">Select a job.</p>
      {/if}
    </div>
  </div>
</section>

<style>
  .drawer {
    position: relative;
    flex: none;
    container-type: inline-size;
    border-top: 1px solid var(--line);
    background: var(--panel);
    min-height: 0;
    font-size: 12px;
  }
  .panes {
    height: 100%;
    display: grid;
    grid-template-columns: minmax(min(240px, 40%), 34%) minmax(0, 1fr);
  }
  .drawer :global(.jobs-split) {
    position: absolute;
    top: -3px;
    left: 0;
    right: 0;
    z-index: var(--z-sticky);
  }
  .list,
  .detail {
    display: flex;
    flex-direction: column;
    min-height: 0;
    min-width: 0;
  }
  .list {
    border-right: 1px solid var(--line);
  }
  /* Beside the inspector in a narrow window: the list goes over the job. */
  @container (max-width: 400px) {
    .panes {
      grid-template: minmax(0, 2fr) minmax(0, 3fr) / minmax(0, 1fr);
    }
    .list {
      border-right: 0;
      border-bottom: 1px solid var(--line);
    }
  }
  .detail {
    container-type: inline-size;
  }
  /* The job's name on a line of its own, over the tabs. */
  @container (max-width: 460px) {
    .detail > header {
      flex-wrap: wrap;
      gap: 3px 8px;
      height: auto;
      padding-block: 4px;
    }
    .detail .head {
      flex-basis: 100%;
    }
    .detail .seg {
      margin-right: auto;
    }
  }
  .link {
    color: inherit;
  }
  header {
    flex: none;
    display: flex;
    align-items: center;
    gap: 8px;
    height: 28px;
    padding: 0 10px;
    border-bottom: 1px solid var(--line);
    white-space: nowrap;
  }
  .count,
  .muted {
    color: var(--muted);
  }
  .rows {
    flex: 1;
    overflow-y: auto;
    min-height: 0;
  }
  /* Chromium keeps ClearType inside a scroller only when it paints an opaque background. */
  .rows,
  .steps,
  .files,
  .log {
    background: var(--panel);
  }
  .head {
    flex: 1;
    display: flex;
    gap: 6px;
    align-items: baseline;
    min-width: 0;
    overflow: hidden;
  }
  .title {
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .state {
    font: 10.5px var(--mono);
    color: var(--muted);
  }
  .state.failed {
    color: var(--bad-ink);
  }
  .state.done {
    color: var(--add-ink);
  }
  .err {
    margin: 0;
    padding: 6px 10px;
    background: var(--bad);
    color: var(--bad-ink);
    border-bottom: 1px solid var(--line);
  }
  .body {
    position: relative;
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }
  .empty {
    margin: 0;
    padding: 12px 10px;
    color: var(--muted);
  }
  .steps {
    list-style: none;
    margin: 0;
    padding: 8px 10px;
    display: grid;
    gap: 4px;
    overflow-y: auto;
  }
  .steps li {
    display: grid;
    grid-template-columns: 10px minmax(0, 1fr) 70px;
    gap: 8px;
    align-items: center;
  }
  .dot {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    border: 1.5px solid var(--muted);
  }
  .steps .running .dot {
    border-color: var(--l0);
    background: var(--l0);
  }
  .steps .done .dot {
    border-color: var(--add-ink);
    background: var(--add-ink);
  }
  .steps .failed .dot {
    border-color: var(--bad-ink);
    background: var(--bad-ink);
  }
  .steps .pending,
  .steps .skipped {
    color: var(--muted);
  }
  .steps .skipped span:nth-child(2) {
    text-decoration: line-through;
  }
  .ms {
    font: 11px var(--mono);
    color: var(--muted);
    text-align: right;
  }
  .files {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 80px 64px;
    gap: 3px 10px;
    align-items: center;
    padding: 6px 10px;
    overflow-y: auto;
  }
  .path {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    direction: rtl;
    text-align: left;
  }
  .meter {
    height: 4px;
    border-radius: 2px;
    background: var(--line);
    overflow: hidden;
  }
  .meter i {
    display: block;
    height: 100%;
    background: var(--l0);
  }
  .size {
    font: 11px var(--mono);
    color: var(--muted);
    text-align: right;
  }
  .log {
    flex: 1;
    overflow: auto;
    padding: 6px 10px;
    font: 11px/17px var(--mono);
    user-select: text;
  }
  .ln {
    display: flex;
    gap: 8px;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .ln.command {
    color: var(--l0);
  }
  .ln.error {
    color: var(--bad-ink);
  }
  .at {
    flex: none;
    color: var(--muted);
  }
  .dropped {
    color: var(--muted);
  }
  .copy {
    min-width: 52px;
  }
</style>
