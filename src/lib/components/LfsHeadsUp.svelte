<script lang="ts">
  import type { SceneShare, Share } from "$lib/api";
  import { stem } from "$lib/lfs/partial";
  import { formatBytes } from "$lib/text";

  let {
    waiting,
    offer,
    busy = false,
    ondownload,
    onfollow,
    onshow,
    ondismiss,
  }: {
    /** A download above the limit (R17-B6); shown before an offer. */
    waiting: Share | null;
    /** An unfollowed scene Unity has open (R17-B4). */
    offer: SceneShare | null;
    busy?: boolean;
    ondownload: () => void;
    onfollow: (scene: SceneShare) => void;
    onshow: () => void;
    ondismiss: () => void;
  } = $props();

  const files = (n: number) => `${n} ${n === 1 ? "file" : "files"}`;
</script>

<div class="headsup" role="alert" aria-label="LFS heads-up">
  {#if waiting}
    <b>Your scenes now use {formatBytes(waiting.bytes)} that isn't downloaded</b>
    <p>{files(waiting.files)}, more than gitgud downloads without asking.</p>
    <div class="acts">
      <button class="pri" disabled={busy} onclick={ondownload}>Download {formatBytes(waiting.bytes)}</button>
      <button onclick={onshow}>Show them</button>
      <button class="sm" onclick={ondismiss}>Later</button>
    </div>
  {:else if offer}
    <b>You opened {stem(offer.path)} in Unity</b>
    <p>It uses {formatBytes(offer.alone.bytes)} that isn't downloaded ({files(offer.alone.files)}). Following it keeps it complete on every pull.</p>
    <div class="acts">
      <button class="pri" disabled={busy} onclick={() => onfollow(offer)}>Follow {stem(offer.path)}</button>
      <button onclick={onshow}>Show them</button>
      <button class="sm" onclick={ondismiss}>Not now</button>
    </div>
  {/if}
</div>

<style>
  .headsup {
    border: 1px solid var(--l0);
  }
</style>
