<script lang="ts">
  import { onMount, type Snippet } from "svelte";
  import Dialog from "$lib/components/chrome/Dialog.svelte";

  let {
    title,
    confirm,
    hint,
    bad = false,
    busy = false,
    children,
    onconfirm,
    oncancel,
  }: {
    title: string;
    /** The confirm button's label. */
    confirm: string;
    /** Muted note at the left of the footer: whether it can be undone. */
    hint: string;
    /** Draws the note in red, for what gitgud can't take back. */
    bad?: boolean;
    busy?: boolean;
    children: Snippet;
    onconfirm: () => void;
    oncancel: () => void;
  } = $props();

  let cancelButton = $state<HTMLButtonElement | null>(null);

  onMount(() => {
    cancelButton?.focus();
  });
</script>

<Dialog {title} width={440} {oncancel}>
  <p class="flag" class:bad>{@render children()}</p>
  {#snippet footer()}
    <span class="ab">{hint}</span>
    <span class="sp"></span>
    <button bind:this={cancelButton} onclick={oncancel}><span class="run">Cancel <span class="k">Esc</span></span></button>
    <button class="pri bad" disabled={busy} onclick={onconfirm}>{confirm}</button>
  {/snippet}
</Dialog>

<style>
  p {
    margin: 0;
  }
  .sp {
    flex: 1;
  }
</style>
