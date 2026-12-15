<script lang="ts">
  import type { Snippet } from "svelte";

  /** `children`: a tag on the name's baseline. */
  let { path, children }: { path: string; children?: Snippet } = $props();

  const cut = $derived(path.lastIndexOf("/"));
</script>

<span class="file" title={path}><b>{path.slice(cut + 1)}</b>{#if cut > 0}<span class="folder">{path.slice(0, cut)}</span>{/if}{@render children?.()}</span>

<style>
  .file {
    display: flex;
    align-items: baseline;
    gap: 8px;
    min-width: 0;
    white-space: nowrap;
  }
  b,
  .folder {
    overflow: hidden;
    text-overflow: ellipsis;
  }
  b {
    flex: 0 1 auto;
    min-width: 40px;
    color: var(--fg);
  }
  /* The folder gives way first. */
  .folder {
    flex: 0 100000000 auto;
    min-width: 0;
    color: var(--muted);
  }
</style>
