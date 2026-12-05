<script lang="ts">
  import Icon from "$lib/components/Icon.svelte";
  import { clayPicture } from "$lib/lfs/clay";

  let {
    repoId,
    path,
    signal,
  }: {
    repoId: number;
    /** A prefab whose meshes are on disk, or null for the placeholder. */
    path: string | null;
    signal: AbortSignal;
  } = $props();

  let el = $state<HTMLDivElement>();
  let url = $state<string | null>(null);

  // Drawn once the card scrolls into view; the queue draws one at a time.
  $effect(() => {
    const p = path;
    url = null;
    if (!p || !el || typeof IntersectionObserver === "undefined") {
      return;
    }
    let stale = false;
    const seen = new IntersectionObserver((entries) => {
      if (!entries.some((e) => e.isIntersecting)) {
        return;
      }
      seen.disconnect();
      clayPicture(repoId, p, signal).then(
        (u) => !stale && (url = u),
        (err) => !signal.aborted && console.error(`clay picture of ${p}:`, err),
      );
    });
    seen.observe(el);
    return () => {
      stale = true;
      seen.disconnect();
    };
  });
</script>

<div bind:this={el} class="pic">
  {#if url}
    <img src={url} alt="" />
  {:else}
    <Icon name="file" />
  {/if}
</div>

<style>
  .pic {
    display: grid;
    place-items: center;
    width: 100%;
    height: 100%;
  }
  img {
    width: 100%;
    height: 100%;
    object-fit: contain;
  }
</style>
