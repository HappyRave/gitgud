<script lang="ts">
  import { onMount } from "svelte";
  import Dialog from "./Dialog.svelte";
  import Icon from "./Icon.svelte";

  let {
    branch,
    hasUntracked = false,
    onlyUntracked = false,
    busy = false,
    onsave,
    oncancel,
  }: {
    branch: string;
    hasUntracked?: boolean;
    onlyUntracked?: boolean;
    busy?: boolean;
    onsave: (message: string | null, includeUntracked: boolean) => void;
    oncancel: () => void;
  } = $props();

  let message = $state("");
  let includeUntracked = $state(false);
  let input = $state<HTMLInputElement | null>(null);

  onMount(() => {
    includeUntracked = onlyUntracked;
    requestAnimationFrame(() => input?.focus());
  });

  function submit() {
    if (!busy) {
      onsave(message.trim() || null, includeUntracked);
    }
  }
</script>

<Dialog title="Stash changes on {branch || 'HEAD'}" width={420} hint="Undoable with Ctrl+Z" {oncancel} onsubmit={submit}>
  <label class="field">
    <span class="ab">Message (optional)</span>
    <input bind:this={input} type="text" bind:value={message} placeholder="WIP on {branch || 'HEAD'}" aria-label="Stash message" />
  </label>
  {#if hasUntracked}
    <label class="chk">
      <input type="checkbox" bind:checked={includeUntracked} />
      <span>Include untracked files (<code>-u</code>)</span>
    </label>
  {/if}
  {#snippet actions()}
    <button type="submit" class="pri" disabled={busy}><span class="run">Stash changes <span class="k"><Icon name="kEnter" /></span></span></button>
  {/snippet}
</Dialog>
