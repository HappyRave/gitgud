<script lang="ts">
  import { onMount } from "svelte";
  import type { ResetMode } from "$lib/api";
  import Dialog from "$lib/components/chrome/Dialog.svelte";
  import Icon from "$lib/components/chrome/Icon.svelte";

  let {
    branch,
    shortId,
    subject,
    dirty = false,
    busy = false,
    onreset,
    oncancel,
  }: {
    branch: string;
    shortId: string;
    subject: string;
    dirty?: boolean;
    busy?: boolean;
    onreset: (mode: ResetMode) => void;
    oncancel: () => void;
  } = $props();

  let mode = $state<ResetMode>("mixed");
  let goButton = $state<HTMLButtonElement | null>(null);

  onMount(() => {
    goButton?.focus();
  });

  const MODES: { id: ResetMode; label: string; desc: string }[] = [
    { id: "soft", label: "Soft", desc: "Move branch here; keep all changes staged in the index." },
    { id: "mixed", label: "Mixed", desc: "Move branch here; keep changes unstaged in the working copy." },
    { id: "hard", label: "Hard", desc: "Move branch here and discard staged and working-copy changes (Ctrl+Z restores them)." },
  ];
</script>

<Dialog title="Reset {branch} to {shortId}" width={480} hint="Undoable with Ctrl+Z" {oncancel} onsubmit={() => !busy && onreset(mode)}>
  <p class="ab">Target: <code>{shortId}</code> {subject}</p>
  {#each MODES as m (m.id)}
    <label class="opt" class:sel={mode === m.id} class:warn={m.id === "hard" && mode === "hard"}>
      <input type="radio" name="reset-mode" value={m.id} bind:group={mode} />
      <div>
        <b>{m.label}</b>
        <span class="ab">{m.desc}</span>
      </div>
    </label>
  {/each}
  {#if dirty && mode === "hard"}
    <p class="flag">You have uncommitted changes — Hard reset discards tracked edits (undoable with Ctrl+Z).</p>
  {/if}
  {#snippet actions()}
    <button type="submit" class="pri" bind:this={goButton} disabled={busy}>
      <span class="run">Reset ({mode}) <span class="k"><Icon name="kEnter" /></span></span>
    </button>
  {/snippet}
</Dialog>

<style>
  .opt.warn {
    border-color: var(--bad-ink);
    background: var(--bad);
  }
</style>
