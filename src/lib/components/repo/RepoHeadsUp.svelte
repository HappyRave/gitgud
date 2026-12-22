<script lang="ts">
  import { repoTab } from "$lib/repo/context";
  import LfsHeadsUp from "$lib/components/lfs/LfsHeadsUp.svelte";
  import OverlapHeadsUp from "./OverlapHeadsUp.svelte";

  const { session, nav, actions, edits, watch, follow } = repoTab();

  /** A plan, merge, rebase or cherry-pick is under way: pulling isn't possible, so overlaps wait. */
  const midway = $derived(!!edits.planning || session.midway);
  const busy = $derived(session.busy || !!session.fetching);
</script>

{#if watch.headsUp.length && !midway}
  <OverlapHeadsUp
    files={watch.headsUp}
    {busy}
    onpull={() => {
      watch.dismiss();
      actions.pullAuto();
    }}
    oncommitpull={actions.commitThenPull}
    onmerge={(b) => {
      watch.dismiss();
      nav.openMerge(b);
    }}
    onsee={(file) => nav.revealInGraph(file.newestCommit)}
    ondismiss={() => watch.dismiss()}
  />
{:else if follow.waiting || follow.offers.length}
  <LfsHeadsUp
    waiting={follow.waiting}
    offer={follow.offers[0] ?? null}
    {busy}
    ondownload={actions.downloadForScenes}
    onfollow={actions.followScene}
    onshow={nav.openLfsDownloads}
    ondismiss={() => (follow.waiting ? follow.dismissWaiting() : follow.dismissOffer())}
  />
{/if}
