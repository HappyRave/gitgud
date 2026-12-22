<script lang="ts">
  import { onMount } from "svelte";
  import { fileName, plural } from "$lib/text";
  import Dialog from "$lib/components/chrome/Dialog.svelte";
  import Icon from "$lib/components/chrome/Icon.svelte";
  import PathList from "$lib/components/chrome/PathList.svelte";

  let {
    branch,
    paths = null,
    hasUntracked = false,
    onlyUntracked = false,
    busy = false,
    onsave,
    oncancel,
  }: {
    branch: string;
    /** Only these files go into the stash; all changes when null. */
    paths?: string[] | null;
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

  const only = $derived(paths && (paths.length === 1 ? fileName(paths[0]) : plural(paths.length, "file")));

  function submit() {
    if (!busy) {
      onsave(message.trim() || null, includeUntracked);
    }
  }
</script>

<Dialog
  title={only ? `Stash only ${only}` : `Stash changes on ${branch || "HEAD"}`}
  width={420}
  hint="Undoable with Ctrl+Z"
  {oncancel}
  onsubmit={submit}
>
  {#if paths}
    <PathList {paths} />
  {/if}
  <label class="field">
    <span class="ab">Message (optional)</span>
    <input bind:this={input} type="text" bind:value={message} placeholder="WIP on {branch || 'HEAD'}" aria-label="Stash message" />
  </label>
  {#if hasUntracked && !paths}
    <label class="chk">
      <input type="checkbox" bind:checked={includeUntracked} />
      <span>Include untracked files (<code>-u</code>)</span>
    </label>
  {/if}
  {#snippet actions()}
    <button type="submit" class="pri" disabled={busy}><span class="run">Stash changes <span class="k"><Icon name="kEnter" /></span></span></button>
  {/snippet}
</Dialog>
