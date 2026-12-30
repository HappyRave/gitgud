<script lang="ts">
  import Icon from "$lib/components/chrome/Icon.svelte";

  let {
    theirs,
    branch,
    left,
    total,
    unconfirmed = 0,
    busy = false,
    oncommit,
    onabort,
  }: {
    /** The branch being merged in; `null` when the merge was started outside gitgud. */
    theirs: string | null;
    branch: string;
    left: number;
    total: number;
    unconfirmed?: number;
    busy?: boolean;
    oncommit: () => void;
    onabort: () => void;
  } = $props();

  const done = $derived(left === 0 && unconfirmed === 0);
</script>

<div class="banner" class:done role="region" aria-label="Merge in progress">
  <span class="ic"><Icon name="merge" /></span>
  <span class="what">
    Merging <b>{theirs ?? "another branch"}</b> into <b>{branch}</b>
    ·
    {#if done}
      {total ? `all ${total} ${total === 1 ? "file" : "files"} resolved` : "ready to commit"}
    {:else if left === 0 && unconfirmed > 0}
      {unconfirmed} Smart Merge {unconfirmed === 1 ? "item" : "items"} to verify
    {:else}
      {left} of {total} {total === 1 ? "file" : "files"} left
    {/if}
  </span>
  <span class="sp"></span>
  <button class:pri={done} disabled={!done || busy} title={done ? "Ctrl+Enter in the message" : "Resolve every file first"} onclick={oncommit}>Commit merge</button>
  <button class="bad" disabled={busy} title="Undoable with Ctrl+Z" onclick={onabort}>Abort, back to before</button>
</div>
