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
    /* Where the overlap heads-up sits; the two never show together. */
    position: absolute;
    right: calc(var(--insp-w) + 19px);
    bottom: 12px;
    /* Under dialogs (20). */
    z-index: 19;
    width: min(440px, calc(100% - var(--insp-w) - 40px));
    display: grid;
    gap: 6px;
    padding: 10px 12px;
    border-radius: 6px;
    border: 1px solid #56b4e9;
    background: var(--panel);
    box-shadow: 0 8px 28px #0008;
    font-size: 12.5px;
  }
  b {
    overflow-wrap: anywhere;
  }
  p {
    margin: 0;
    color: var(--muted);
  }
  .acts {
    display: flex;
    gap: 6px;
    flex-wrap: wrap;
  }
</style>
