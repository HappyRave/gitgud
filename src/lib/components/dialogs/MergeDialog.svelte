<script lang="ts">
  import { onMount } from "svelte";
  import { predictMerge } from "$lib/api";
  import { getRepoProgress } from "$lib/repo/activity";
  import { plural } from "$lib/text";
  import Dialog from "$lib/components/chrome/Dialog.svelte";
  import Icon from "$lib/components/chrome/Icon.svelte";
  import PathList from "$lib/components/chrome/PathList.svelte";

  let {
    repoId,
    branch,
    label = branch,
    into,
    dirty = false,
    busy = false,
    onmerge,
    oncancel,
  }: {
    repoId: number;
    /** The branch (or commit id) to merge in. */
    branch: string;
    /** How the title names it, when not by `branch`. */
    label?: string;
    /** The current branch. */
    into: string;
    /** Uncommitted changes in the working copy. */
    dirty?: boolean;
    busy?: boolean;
    onmerge: () => void;
    oncancel: () => void;
  } = $props();

  let conflicts = $state<string[] | null>(null);
  let error = $state<string | null>(null);
  let mergeButton = $state<HTMLButtonElement | null>(null);
  const repoProgress = getRepoProgress();

  onMount(() => {
    mergeButton?.focus();
    repoProgress.activity("Checking for merge conflicts…", () => predictMerge(repoId, branch)).then(
      (paths) => (conflicts = paths),
      (err) => (error = String(err)),
    );
  });
</script>

<Dialog title="Merge {label} into {into}" hint="Undoable with Ctrl+Z" {oncancel} onsubmit={() => !error && !busy && onmerge()}>
  {#snippet heading()}Merge <b>{label}</b> into <b>{into}</b>{/snippet}
  <div class="pred" aria-live="polite">
    {#if error}
      <p role="alert">{error}</p>
    {:else if conflicts === null}
      <p class="ab">Checking for conflicts…</p>
    {:else if conflicts.length === 0}
      <p class="ok"><Icon name="check" /> No conflicts expected. The merge will be committed.</p>
    {:else}
      <p class="flag">{plural(conflicts.length, "conflict")} to resolve:</p>
      <PathList paths={conflicts} />
    {/if}
    {#if dirty}
      <p class="ab">Uncommitted changes present. Git aborts if they would be overwritten.</p>
    {/if}
  </div>
  {#snippet actions()}
    <button type="submit" class="pri" bind:this={mergeButton} disabled={!!error || busy}><span class="run">Merge <span class="k"><Icon name="kEnter" /></span></span></button>
  {/snippet}
</Dialog>

<style>
  .pred p {
    margin: 0 0 6px;
  }
</style>
