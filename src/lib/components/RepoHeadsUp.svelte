<script lang="ts">
  import type { LfsFollow } from "$lib/lfs/follow.svelte";
  import type { OverlapWatch } from "$lib/overlap/watch.svelte";
  import { getRepoActions } from "$lib/repo/actions.svelte";
  import LfsHeadsUp from "./LfsHeadsUp.svelte";
  import OverlapHeadsUp from "./OverlapHeadsUp.svelte";

  const actions = getRepoActions()!;

  let {
    watch,
    follow,
    midway = false,
    busy,
  }: {
    watch: OverlapWatch;
    follow: LfsFollow;
    /** A plan, merge, rebase or cherry-pick is under way: pulling isn't possible, so overlaps wait. */
    midway?: boolean;
    busy: boolean;
  } = $props();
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
      actions.openMerge(b);
    }}
    onsee={actions.seeTheirChange}
    ondismiss={() => watch.dismiss()}
  />
{:else if follow.waiting || follow.offers.length}
  <LfsHeadsUp
    waiting={follow.waiting}
    offer={follow.offers[0] ?? null}
    {busy}
    ondownload={() => actions.followLfs(null, null)}
    onfollow={actions.followScene}
    onshow={() => {
      actions.ask = { kind: "lfs" };
    }}
    ondismiss={() => (follow.waiting ? follow.dismissWaiting() : follow.dismissOffer())}
  />
{/if}
