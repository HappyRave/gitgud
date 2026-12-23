<script lang="ts">
  import { onMount } from "svelte";
  import type { Reversion } from "$lib/api";
  import Dialog from "$lib/components/chrome/Dialog.svelte";

  let {
    reversions,
    amend = false,
    busy = false,
    onconfirm,
    oncancel,
  }: {
    /** The commits that would be undone, each with its files. */
    reversions: Reversion[];
    amend?: boolean;
    busy?: boolean;
    onconfirm: () => void;
    oncancel: () => void;
  } = $props();

  let cancelButton = $state<HTMLButtonElement | null>(null);

  const files = $derived(new Set(reversions.flatMap((r) => r.paths)).size);

  onMount(() => {
    cancelButton?.focus();
  });
</script>

<Dialog title="This commit undoes {reversions.length === 1 ? 'an earlier commit' : `${reversions.length} earlier commits`}" width={520} {oncancel}>
  <p class="flag">It takes back what was done to {files === 1 ? "this file" : `these ${files} files`} in:</p>
  <ul class="commits">
    {#each reversions as r (r.commit)}
      <li>
        <b>{r.subject}</b> <span class="ab">{r.shortId} · {r.author}</span>
        <ul>
          {#each r.paths as path (path)}<li class="path" title={path}>{path}</li>{/each}
        </ul>
      </li>
    {/each}
  </ul>
  {#snippet footer()}
    <span class="ab">Unless you mean to, cancel and check {files === 1 ? "this file" : "these files"}</span>
    <span class="sp"></span>
    <button bind:this={cancelButton} onclick={oncancel}><span class="run">Cancel <span class="k">Esc</span></span></button>
    <button class="pri bad" disabled={busy} onclick={onconfirm}>{amend ? "Amend anyway" : "Commit anyway"}</button>
  {/snippet}
</Dialog>

<style>
  p {
    margin: 0;
  }
  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .commits {
    display: grid;
    gap: 8px;
    max-height: 40vh;
    overflow: auto;
  }
  .path {
    padding-left: 12px;
    overflow-wrap: anywhere;
  }
  .sp {
    flex: 1;
  }
</style>
