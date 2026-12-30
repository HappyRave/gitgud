<script lang="ts">
  import { repoTab } from "$lib/repo/context";
  import Icon from "$lib/components/chrome/Icon.svelte";
  import MergeBanner from "$lib/components/merge/MergeBanner.svelte";
  import RebaseBanner from "$lib/components/merge/RebaseBanner.svelte";
  import SequencerBanner from "$lib/components/merge/SequencerBanner.svelte";

  const { session, edits, conflicts } = repoTab();

  const merging = $derived(session.merging);
  const planning = $derived(edits.planning);
  const rebasing = $derived(session.rebasing);
  const sequencer = $derived(session.sequencer);
  const busy = $derived(session.busy);
</script>

{#if merging}
  <MergeBanner
    theirs={merging.theirs}
    branch={session.branchName}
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
    color: var(--fg);
    border-bottom: 1px solid var(--line);
    font-weight: 500;
    white-space: nowrap;
    flex: none;
  }
  .banner.plan > :global(.icon) {
    color: var(--l0);
  }
</style>
