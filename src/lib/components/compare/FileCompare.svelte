<script lang="ts">
  import { compareSides, fileLabels, type PickedFile } from "$lib/compare/files";
  import { imageUrl, isImage } from "$lib/images";
  import FilePreview from "$lib/components/viewers/FilePreview.svelte";
  import ImageDiff from "$lib/components/viewers/ImageDiff.svelte";
  import { dropViewerSlot } from "$lib/viewers/slot.svelte";

  dropViewerSlot();

  let {
    repoId,
    files,
    bust = 0,
    onclose,
  }: {
    repoId: number;
    /** Two or more files; the first is compared with the one picked from the rest. */
    files: PickedFile[];
    bust?: number;
    onclose: () => void;
  } = $props();

  let picked = $state(1);
  $effect(() => {
    void files;
    picked = 1;
  });
  const other = $derived(Math.min(picked, files.length - 1));
  const labels = $derived(fileLabels(files));
  const sides = $derived(compareSides(files, other));
</script>

<section class="file-compare" aria-label="Compare files">
  <h3 class="dh">
    <span class="name" title={files[0].path}>{labels[0]}</span>
    <span class="vs">vs</span>
    {#if files.length > 2}
      <select aria-label="Compare with" value={other} onchange={(e) => (picked = Number(e.currentTarget.value))}>
        {#each files.slice(1) as f, i (f.path)}
          <option value={i + 1}>{labels[i + 1]}</option>
        {/each}
      </select>
    {:else}
      <span class="name" title={files[1].path}>{labels[1]}</span>
    {/if}
    <button type="button" class="bare mode" onclick={onclose}>Close</button>
  </h3>
  {#if isImage(sides.after.path!)}
    <ImageDiff
      path={sides.after.path}
      before={{ label: sides.before.label, url: imageUrl(repoId, sides.before.path!, sides.before.at, bust) }}
      after={{ label: sides.after.label, url: imageUrl(repoId, sides.after.path!, sides.after.at, bust) }}
    />
  {:else}
    <FilePreview {repoId} path={sides.after.path!} before={sides.before} after={sides.after} {bust} />
  {/if}
</section>

<style>
  .file-compare {
    display: flex;
    flex-direction: column;
    flex: 1;
    min-height: 0;
  }
  .file-compare > :global(:last-child) {
    flex: 1;
    min-height: 0;
  }
  .dh {
    display: flex;
    align-items: center;
    gap: 8px;
    min-height: 28px;
    margin: 0;
    padding: 0 10px;
    background: var(--bg);
    border-bottom: 1px solid var(--line);
    font: 600 12px var(--body);
  }
  .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .vs {
    flex: none;
    color: var(--muted);
    font: 11px var(--mono);
  }
  select {
    min-width: 0;
    font: 600 12px var(--body);
  }
  .mode {
    margin-left: auto;
    border: 0;
    background: transparent;
    padding: 0;
    height: auto;
    color: var(--muted);
    font: 11px var(--mono);
    cursor: default;
  }
  .mode:hover {
    color: var(--fg);
    text-decoration: underline;
  }
</style>
