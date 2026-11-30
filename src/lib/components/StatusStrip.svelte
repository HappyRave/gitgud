<script lang="ts">
  import { cancelTask, gitInfo, type Overlap, type Progress, type TaskOp } from "$lib/api";
  import AppStatsBar from "$lib/components/AppStatsBar.svelte";
  import LoadingBar from "$lib/components/LoadingBar.svelte";
  import { stripLabel } from "$lib/overlap/radar";
  import { repoName } from "$lib/text";

  let {
    repoId,
    root,
    fetching,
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
    fetching: { op: TaskOp; progress: Progress | null } | null;
    busy: boolean;
    /** What the write queue is doing. */
    working: string;
    notice: string | null;
    upstreamLine: string | null;
    radar: Overlap | null;
    active: boolean;
    git: ReturnType<typeof gitInfo>;
    onopensettings?: () => void;
  } = $props();

  const radarLabel = $derived(stripLabel(radar));
</script>

<footer class="strip">
  {#if fetching && repoId !== null}
    {@const id = repoId}
    {@const pct = fetching.progress?.percent ?? 0}
    {@const opLabel = { fetch: "Fetch", pull: "Pull", push: "Push", lfs: "LFS download" }[fetching.op]}
    {@const verb = { fetch: "Fetching", pull: "Pulling", push: "Pushing", lfs: "Downloading" }[fetching.op]}
    <span class="task" aria-label="{opLabel} progress">
      {fetching.op === "push" ? "↑" : "↓"} {verb}…
      {#if fetching.progress}
        {fetching.progress.phase} {fetching.progress.percent}%
      {/if}
      <span class="bar" aria-hidden="true"><i style:width="{pct}%"></i></span>
      <button class="bare link" onclick={() => cancelTask(id)}>Cancel</button>
    </span>
  {:else if busy}
    <LoadingBar label={working} />
  {:else if notice}
    <span role="status">{notice}</span>
  {:else if upstreamLine}
    <span class="muted">● {upstreamLine}</span>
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

<style>
  .strip {
    display: flex;
    align-items: center;
    gap: 14px;
    height: 24px;
    padding: 0 10px;
    flex: none;
    background: var(--panel);
    border-top: 1px solid var(--line);
    color: var(--muted);
    font-size: 11.5px;
    white-space: nowrap;
    overflow: hidden;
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
    color: var(--fg);
  }
  .bar {
    width: 120px;
    height: 5px;
    border-radius: 3px;
    background: var(--line);
    overflow: hidden;
  }
  .bar i {
    display: block;
    height: 100%;
    background: var(--l0);
    transition: width 0.2s;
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
