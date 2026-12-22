<script lang="ts">
  import { onMount } from "svelte";
  import { validRefName } from "$lib/refs/refName";
  import Dialog from "$lib/components/chrome/Dialog.svelte";
  import Icon from "$lib/components/chrome/Icon.svelte";

  let {
    mode,
    currentName = "",
    atLabel = null,
    remoteBranch = null,
    startName = "",
    busy = false,
    onsubmit,
    oncancel,
  }: {
    mode: "create" | "rename" | "checkoutRemote";
    currentName?: string;
    atLabel?: string | null;
    remoteBranch?: string | null;
    /** What a new branch's name starts as: a folder, or the whole name. */
    startName?: string;
    busy?: boolean;
    onsubmit: (name: string, checkout: boolean) => void;
    oncancel: () => void;
  } = $props();

  let name = $state("");
  let checkout = $state(true);
  let input = $state<HTMLInputElement | null>(null);

  const title = $derived(
    mode === "rename"
      ? `Rename branch ${currentName}`
      : mode === "checkoutRemote"
        ? `Check out ${remoteBranch ?? ""}`
        : "New branch",
  );
  const valid = $derived(validRefName(name.trim()));

  onMount(() => {
    name = mode === "rename" ? currentName : mode === "checkoutRemote" ? (remoteBranch?.split("/").slice(1).join("/") ?? "") : startName;
    requestAnimationFrame(() => {
      input?.focus();
      if (!name.endsWith("/")) {
        input?.select();
      }
    });
  });

  function submit() {
    if (valid && !busy) {
      onsubmit(name.trim(), checkout);
    }
  }
</script>

<Dialog {title} width={420} hint="Undoable with Ctrl+Z" {oncancel} onsubmit={submit}>
  {#if atLabel}
    <p class="ab">Starts at {atLabel}</p>
  {/if}
  <label class="field">
    <span class="ab">{mode === "rename" ? "New branch name" : "Branch name"}</span>
    <input bind:this={input} type="text" bind:value={name} placeholder="feature/my-change" aria-label="Branch name" />
  </label>
  {#if mode === "create"}
    <label class="chk">
      <input type="checkbox" bind:checked={checkout} />
      <span>Check out immediately</span>
    </label>
  {/if}
  {#snippet actions()}
    <button type="submit" class="pri" disabled={!valid || busy}>
      <span class="run">{mode === "rename" ? "Rename" : mode === "checkoutRemote" ? "Check out" : "Create branch"} <span class="k"><Icon name="kEnter" /></span></span>
    </button>
  {/snippet}
</Dialog>
