<script lang="ts">
  import { onMount } from "svelte";
  import { predictRebase, type RebasePlan } from "$lib/api";
  import { getRepoProgress } from "$lib/repo/activity";
  import { plural } from "$lib/text";
  import Dialog from "$lib/components/chrome/Dialog.svelte";
  import Icon from "$lib/components/chrome/Icon.svelte";
  import PathList from "$lib/components/chrome/PathList.svelte";

  let {
    repoId,
    onto,
    branch,
    dirty = false,
    busy = false,
    onrebase,
    oncancel,
  }: {
    repoId: number;
    /** The branch to rebase onto. */
    onto: string;
    /** The current branch, which gets rewritten. */
    branch: string;
    dirty?: boolean;
    busy?: boolean;
    onrebase: () => void;
    oncancel: () => void;
  } = $props();

  let plan = $state<RebasePlan | null>(null);
  let error = $state<string | null>(null);
  let goButton = $state<HTMLButtonElement | null>(null);

  const nothing = $derived(!!plan && plan.behind === 0);
  const repoProgress = getRepoProgress();

  onMount(() => {
    goButton?.focus();
    repoProgress.activity("Checking rebase steps…", () => predictRebase(repoId, onto)).then(
      (p) => (plan = p),
      (err) => (error = String(err)),
    );
  });
</script>

<Dialog title="Rebase {branch} onto {onto}" width={480} hint="Rewrites {branch}; undoable with Ctrl+Z" {oncancel} onsubmit={() => !error && !nothing && !busy && onrebase()}>
  {#snippet heading()}Rebase <b>{branch}</b> onto <b>{onto}</b>{/snippet}
  <div class="pred" aria-live="polite">
    {#if error}
      <p role="alert">{error}</p>
    {:else if !plan}
      <p class="ab">Checking each step for conflicts…</p>
    {:else if nothing}
      <p class="ok"><Icon name="check" /> {branch} already contains everything on {onto}: nothing to do.</p>
    {:else if plan.commits === 0}
      <p class="ok"><Icon name="check" /> No commits of its own: {branch} moves forward to {onto}.</p>
    {:else}
      <p>Replays {plural(plan.commits, "commit")} of {branch} on top of {plural(plan.behind, "new commit")} from {onto}.</p>
      {#if plan.conflict}
        <p class="flag">
          Step {plan.conflict.step} ({plan.conflict.shortId} "{plan.conflict.subject}") will conflict; the rebase stops
          there for you to resolve.
        </p>
        <PathList paths={plan.conflict.paths} />
      {:else}
        <p class="ok"><Icon name="check" /> No conflicts expected.</p>
      {/if}
    {/if}
    {#if dirty}
      <p class="ab">You have uncommitted changes. git stops if the rebase would overwrite them.</p>
    {/if}
  </div>
  {#snippet actions()}
    <button type="submit" class="pri" bind:this={goButton} disabled={!!error || nothing || busy}><span class="run">Rebase <span class="k"><Icon name="kEnter" /></span></span></button>
  {/snippet}
</Dialog>

<style>
  .pred p {
    margin: 0 0 6px;
  }
</style>
