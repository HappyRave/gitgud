<script lang="ts">
  import type { MergeState, RebaseState, SequencerState } from "$lib/api";
  import type { Conflicts } from "$lib/merge/conflicts.svelte";
  import type { HistoryEdits } from "$lib/plan/edits.svelte";
  import Icon from "$lib/components/chrome/Icon.svelte";
  import MergeBanner from "$lib/components/merge/MergeBanner.svelte";
  import RebaseBanner from "$lib/components/merge/RebaseBanner.svelte";
  import SequencerBanner from "$lib/components/merge/SequencerBanner.svelte";

  let {
    merging,
    planning,
    rebasing,
    sequencer,
    branchName,
    conflicts,
    busy,
  }: {
    merging: MergeState | null;
    planning: HistoryEdits["planning"];
    rebasing: RebaseState | null;
    sequencer: SequencerState | null;
    branchName: string;
    conflicts: Conflicts;
    busy: boolean;
  } = $props();
</script>

{#if merging}
  <MergeBanner
    theirs={merging.theirs}
    branch={branchName}
    left={conflicts.left}
    total={merging.conflicts.length}
    unconfirmed={conflicts.unconfirmed}
    {busy}
    oncommit={conflicts.commit}
    onabort={conflicts.abortMerge}
  />
{:else if planning}
  <div class="banner plan" role="region" aria-label="Planning">
    <Icon name="edit" /> Planning a history edit of <b>{planning.plan.branch}</b> · nothing changes until Start
    <span class="sp"></span>
    <span class="ab">Ctrl+Z after Start undoes the whole rebase</span>
  </div>
{:else if rebasing}
  <RebaseBanner
    rebase={rebasing}
    {busy}
    oncontinue={() => conflicts.stepRebase("continue")}
    onskip={() => conflicts.stepRebase("skip")}
    onabort={() => conflicts.stepRebase("abort")}
  />
{:else if sequencer}
  <SequencerBanner
    {sequencer}
    {busy}
    oncontinue={() => conflicts.stepSequencer("continue")}
    onabort={() => conflicts.stepSequencer("abort")}
  />
{/if}

<style>
  .banner.plan {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 6px 12px;
    background: var(--sel);
    border-bottom: 1px solid var(--line);
    font-weight: 500;
    white-space: nowrap;
    flex: none;
  }
</style>
