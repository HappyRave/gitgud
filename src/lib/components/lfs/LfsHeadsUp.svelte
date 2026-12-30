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
    <b>Followed scenes require {formatBytes(waiting.bytes)} not downloaded</b>
    <p>{files(waiting.files)}. Exceeds the automatic download limit (500 MB).</p>
    <div class="acts">
      <button class="pri" disabled={busy} onclick={ondownload}>Download {formatBytes(waiting.bytes)}</button>
      <button onclick={onshow}>Details</button>
      <button class="sm" onclick={ondismiss}>Later</button>
    </div>
  {:else if offer}
    <b>{stem(offer.path)} is open in Unity</b>
    <p>{formatBytes(offer.alone.bytes)} of its LFS files is not downloaded ({files(offer.alone.files)}). Follow the scene to download them, now and on each pull.</p>
    <div class="acts">
      <button class="pri" disabled={busy} onclick={() => onfollow(offer)}>Follow {stem(offer.path)}</button>
      <button onclick={onshow}>Details</button>
      <button class="sm" onclick={ondismiss}>Dismiss</button>
    </div>
  {/if}
</div>

<style>
  .headsup {
    border: 1px solid var(--l0);
  }
</style>
