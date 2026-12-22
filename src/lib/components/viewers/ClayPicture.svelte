<script lang="ts" module>
  const pendingObservers = new Map<Element, () => void>();
  let sharedObserver: IntersectionObserver | null = null;

  function observeCard(el: Element, onVisible: () => void): () => void {
    pendingObservers.set(el, onVisible);
    sharedObserver ??= new IntersectionObserver((entries) => {
      for (const entry of entries) {
        if (!entry.isIntersecting) {
          continue;
        }
        const cb = pendingObservers.get(entry.target);
        if (cb) {
          pendingObservers.delete(entry.target);
          sharedObserver?.unobserve(entry.target);
          cb();
        }
      }
      if (pendingObservers.size === 0) {
        sharedObserver?.disconnect();
        sharedObserver = null;
      }
    });
    sharedObserver.observe(el);
    return () => {
      pendingObservers.delete(el);
      sharedObserver?.unobserve(el);
      if (pendingObservers.size === 0) {
        sharedObserver?.disconnect();
        sharedObserver = null;
      }
    };
  }
</script>

<script lang="ts">
  import Icon from "$lib/components/chrome/Icon.svelte";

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
    const stop = observeCard(el, () => {
      import("$lib/lfs/clay")
        .then(({ clayPicture }) => clayPicture(repoId, p, signal))
        .then(
          (u) => !stale && (url = u),
          (err) => !signal.aborted && console.error(`clay picture of ${p}:`, err),
        );
    });
    return () => {
      stale = true;
      stop();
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
