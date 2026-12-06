<script lang="ts">
  import { cancelTask, gitInfo, type Overlap, type Progress, type TaskOp } from "$lib/api";
  import { cloneTask } from "$lib/clone.svelte";
  import AppStatsBar from "$lib/components/AppStatsBar.svelte";
  import Icon from "$lib/components/Icon.svelte";
  import GlyphText from "$lib/components/GlyphText.svelte";
  import LoadingBar from "$lib/components/LoadingBar.svelte";
  import { stripLabel } from "$lib/overlap/radar";
  import { taskFraction, taskText } from "$lib/taskProgress";
  import { repoName } from "$lib/text";
  import { ReactiveHold } from "$lib/hold.svelte";
  import { windowSize } from "$lib/windowSize.svelte";

  let {
    repoId,
    root,
    fetching,
    busy,
    working,
    writeWorking = null,
    notice,
    upstreamLine,
    radar,
    active,
    git,
    onopensettings,
    onshowclone,
    onerror,
  }: {
    repoId: number | null;
    root: string | null;
    fetching: { op: TaskOp; progress: Progress | null } | null;
    busy: boolean;
    /** What the write queue or active background work is doing. */
    working: string;
    /** Currently running write-queue label when shown alongside `fetching`. */
    writeWorking?: string | null;
    notice: string | null;
    upstreamLine: string | null;
    radar: Overlap | null;
    active: boolean;
    git: ReturnType<typeof gitInfo>;
    onopensettings?: () => void;
    onshowclone?: () => void;
    onerror?: (message: string) => void;
  } = $props();

  const radarLabel = $derived(stripLabel(radar));
  let cancelling = $state(false);
  let cancellingOp = $state<TaskOp | null>(null);
  let cancellingClone = $state(false);

  $effect(() => {
    const op = fetching?.op ?? null;
    if (op === null || op !== cancellingOp) {
      cancelling = false;
      cancellingOp = op;
    }
  });

  $effect(() => {
    if (!cloneTask.running) {
      cancellingClone = false;
    }
  });

  function doCancelTask(id: number) {
    if (cancelling) {
      return;
    }
    cancelling = true;
    cancelTask(id).catch((err) => {
      cancelling = false;
      onerror?.(String(err));
    });
  }

  function doCancelClone() {
    if (cancellingClone) {
      return;
    }
    cancellingClone = true;
    cloneTask.cancel().catch((err) => {
      cancellingClone = false;
      onerror?.(String(err));
    });
  }

  // R14: a short window gives the strip's row back; a running task or a notice floats over the
  // bottom-left. R15: the row closes, the bar shrinks into the pill and slides away while idle.
  const holds = {
    float: new ReactiveHold(480, () => windowSize.height),
    stats: new ReactiveHold(640, () => windowSize.width),
  };
  const floating = $derived(holds.float.value);
  const noStats = $derived(holds.stats.value || floating);
</script>

{#snippet cloneChip()}
  {#if cloneTask.running}
    <span class="chip-task">
      Cloning {repoName(cloneTask.running.dest)}…
      {#if onshowclone}<button type="button" class="bare link" onclick={onshowclone}>Show</button>{/if}
      <button type="button" class="bare link" disabled={cancellingClone} onclick={doCancelClone}>{cancellingClone ? "Cancelling…" : "Cancel"}</button>
    </span>
  {/if}
{/snippet}

<div class="slot" class:floating>
<footer class="strip" class:idle={!fetching && !busy && !notice && !cloneTask.running} class:no-stats={noStats}>
  {#if fetching && repoId !== null}
    {@const id = repoId}
    {@const opLabel = { fetch: "Fetch", pull: "Pull", push: "Push", lfs: "LFS download" }[fetching.op]}
    {@const verb = { fetch: "Fetching", pull: "Pulling", push: "Pushing", lfs: "Downloading" }[fetching.op]}
    <span class="task" aria-label="{opLabel} progress">
      <Icon name={fetching.op === "push" ? "kUp" : "kDown"} />
      <LoadingBar label={taskText(verb, fetching.progress)} value={taskFraction(fetching.progress)} />
      {#if fetching.progress?.cancellable !== false}
        <button class="bare link" disabled={cancelling} onclick={() => doCancelTask(id)}>{cancelling ? "Cancelling…" : "Cancel"}</button>
      {/if}
    </span>
    {#if writeWorking}
      <span class="chip-busy" title={writeWorking}>· {writeWorking}</span>
    {/if}
    {@render cloneChip()}
  {:else if busy}
    <LoadingBar label={working} />
    {@render cloneChip()}
  {:else if cloneTask.running}
    <span class="task" aria-label="Clone progress">
      <Icon name="kDown" />
      <LoadingBar label={taskText(`Cloning ${repoName(cloneTask.running.dest)}`, cloneTask.progress)} value={taskFraction(cloneTask.progress)} />
      {#if onshowclone}<button type="button" class="bare link" onclick={onshowclone}>Show</button>{/if}
      <button type="button" class="bare link" disabled={cancellingClone} onclick={doCancelClone}>{cancellingClone ? "Cancelling…" : "Cancel"}</button>
    </span>
  {:else if notice}
    <span role="status">{notice}</span>
  {:else if upstreamLine}
    <span class="muted"><Icon name="dot" /> <GlyphText text={upstreamLine} /></span>
    {#if radarLabel}
      <span class="radar {radarLabel.risk}" title="Overlap radar: files you changed that also changed on the remote">
        {radarLabel.risk === "wontMerge" ? "!" : "~"}
        {radarLabel.text}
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
    --fold: 0.26s cubic-bezier(0.2, 0.7, 0.2, 1);
    position: relative;
    flex: none;
    height: 24px;
    z-index: 30;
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
    interpolate-size: allow-keywords;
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
    box-shadow: 0 6px 20px color-mix(in srgb, #000 22%, transparent);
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
  .strip.no-stats > :global(.stats) {
    width: 0;
    opacity: 0;
  }
  @media (prefers-reduced-motion: reduce) {
    .slot {
      --fold: 0s;
    }
  }
  .strip [role="status"] {
    color: var(--fg);
  }
  .strip .muted {
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .sp {
    flex: 1;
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
  .task {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
    color: var(--fg);
  }
  .chip-busy {
    color: var(--muted);
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .chip-task {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    color: var(--muted);
    border-left: 1px solid var(--line);
    padding-left: 10px;
  }
  .link:disabled {
    opacity: 0.6;
  }
  .link {
    all: unset;
    color: var(--l0);
    cursor: default;
  }
  .link:hover {
    text-decoration: underline;
  }
  .bad {
    color: var(--bad-ink);
  }
</style>
