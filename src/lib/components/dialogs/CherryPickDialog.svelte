<script lang="ts">
  import { onMount } from "svelte";
  import { predictCherryPick, predictRevert } from "$lib/api";
  import { getRepoProgress } from "$lib/repo/activity";
  import Dialog from "$lib/components/chrome/Dialog.svelte";
  import Icon from "$lib/components/chrome/Icon.svelte";
  import PathList from "$lib/components/chrome/PathList.svelte";

  let {
    repoId,
    commit,
    shortId,
    subject,
    branch,
    kind = "cherryPick",
    busy = false,
    onconfirm,
    oncancel,
  }: {
    repoId: number;
    commit: string;
    shortId: string;
    subject: string;
    branch: string;
    kind?: "cherryPick" | "revert";
    busy?: boolean;
    onconfirm: () => void;
    oncancel: () => void;
  } = $props();

  let conflicts = $state<string[] | null>(null);
  let error = $state<string | null>(null);
  let goButton = $state<HTMLButtonElement | null>(null);

  const verb = $derived(kind === "cherryPick" ? "Cherry-pick" : "Revert");
  const repoProgress = getRepoProgress();

  onMount(() => {
    goButton?.focus();
    const predict = kind === "cherryPick" ? predictCherryPick : predictRevert;
    repoProgress.activity(`Checking ${verb.toLowerCase()}…`, () => predict(repoId, commit)).then(
      (paths) => (conflicts = paths),
      (err) => (error = String(err)),
    );
  });
</script>

<Dialog title="{verb} {shortId} onto {branch}" width={460} hint="Undoable with Ctrl+Z" {oncancel} onsubmit={() => !error && !busy && onconfirm()}>
  <p class="ab"><code>{shortId}</code> {subject}</p>
  {#if error}
    <p role="alert" class="flag bad">{error}</p>
  {:else if conflicts === null}
    <p class="ab">Checking for conflicts…</p>
  {:else if conflicts.length === 0}
    <p class="ok"><Icon name="check" /> No conflicts expected: commits onto {branch} right away.</p>
  {:else}
    <p class="flag">
      {conflicts.length} {conflicts.length === 1 ? "file" : "files"} will conflict; you resolve them before finishing.
    </p>
    <PathList paths={conflicts} />
  {/if}
  {#snippet actions()}
    <button type="submit" class="pri" bind:this={goButton} disabled={!!error || busy}>
      <span class="run">{verb} <span class="k"><Icon name="kEnter" /></span></span>
    </button>
  {/snippet}
</Dialog>

<style>
  p {
    margin: 0;
  }
</style>
