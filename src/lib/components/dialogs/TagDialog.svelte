<script lang="ts">
  import { onMount } from "svelte";
  import { validRefName } from "$lib/refs/refName";
  import Dialog from "$lib/components/chrome/Dialog.svelte";
  import Icon from "$lib/components/chrome/Icon.svelte";

  let {
    targetLabel = null,
    busy = false,
    onsubmit,
    oncancel,
  }: {
    targetLabel?: string | null;
    busy?: boolean;
    onsubmit: (name: string, message: string | null) => void;
    oncancel: () => void;
  } = $props();

  let name = $state("");
  let message = $state("");
  let input = $state<HTMLInputElement | null>(null);

  const valid = $derived(validRefName(name.trim()));

  onMount(() => {
    requestAnimationFrame(() => input?.focus());
  });

  function submit() {
    if (valid && !busy) {
      onsubmit(name.trim(), message.trim() || null);
    }
  }
</script>

<Dialog title="New tag" width={420} hint={message.trim() ? "Annotated tag" : "Lightweight tag"} {oncancel} onsubmit={submit}>
  {#if targetLabel}
    <p class="ab">Points to {targetLabel}</p>
  {/if}
  <label class="field">
    <span class="ab">Tag name</span>
    <input bind:this={input} type="text" bind:value={name} placeholder="v1.0.0" aria-label="Tag name" />
  </label>
  <label class="field">
    <span class="ab">Annotation message (optional)</span>
    <textarea rows="3" bind:value={message} placeholder="Leave empty for a lightweight tag" aria-label="Annotation message"></textarea>
  </label>
  {#snippet actions()}
    <button type="submit" class="pri" disabled={!valid || busy}><span class="run">Create tag <span class="k"><Icon name="kEnter" /></span></span></button>
  {/snippet}
</Dialog>

<style>
  textarea {
    resize: vertical;
    font: inherit;
  }
</style>
