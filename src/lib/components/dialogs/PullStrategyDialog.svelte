<script lang="ts">
  import { onMount } from "svelte";
  import Dialog from "$lib/components/chrome/Dialog.svelte";
  import Icon from "$lib/components/chrome/Icon.svelte";

  let {
    ahead,
    behind,
    upstream,
    busy = false,
    onpull,
    oncancel,
  }: {
    ahead: number;
    behind: number;
    upstream: string;
    busy?: boolean;
    onpull: (strategy: "merge" | "rebase", remember: boolean) => void;
    oncancel: () => void;
  } = $props();

  let strategy = $state<"merge" | "rebase">("rebase");
  let remember = $state(true);
  let goButton = $state<HTMLButtonElement | null>(null);

  onMount(() => {
    goButton?.focus();
  });
</script>

<Dialog title="Branch diverged from {upstream}" width={480} hint="Undoable with Ctrl+Z" {oncancel} onsubmit={() => !busy && onpull(strategy, remember)}>
  <p class="desc">
    You have <b>{ahead}</b> local {ahead === 1 ? "commit" : "commits"} and <b>{upstream}</b> has
    <b>{behind}</b> {behind === 1 ? "commit" : "commits"}. Choose how to combine them:
  </p>
  <label class="opt" class:sel={strategy === "rebase"}>
    <input type="radio" name="pull-strategy" value="rebase" bind:group={strategy} />
    <div>
      <b>Rebase local commits on top</b>
      <span class="ab">Replays your {ahead} {ahead === 1 ? "commit" : "commits"} cleanly above {upstream}; no merge commit.</span>
    </div>
  </label>
  <label class="opt" class:sel={strategy === "merge"}>
    <input type="radio" name="pull-strategy" value="merge" bind:group={strategy} />
    <div>
      <b>Merge {upstream} into current branch</b>
      <span class="ab">Creates a merge commit joining both histories as they happened.</span>
    </div>
  </label>
  <label class="chk">
    <input type="checkbox" bind:checked={remember} />
    <span>Remember for this repository (<code>pull.rebase = {strategy === "rebase" ? "true" : "false"}</code>)</span>
  </label>
  {#snippet actions()}
    <button type="submit" class="pri" bind:this={goButton} disabled={busy}>
      <span class="run">Pull ({strategy}) <span class="k"><Icon name="kEnter" /></span></span>
    </button>
  {/snippet}
</Dialog>
