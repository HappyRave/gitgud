<script lang="ts">
  import { onMount, tick } from "svelte";
  import { headDistance, type Distance } from "$lib/api";
  import type { ResetChoice } from "$lib/repo/dialogs";
  import { plural } from "$lib/text";
  import Dialog from "$lib/components/chrome/Dialog.svelte";
  import Icon from "$lib/components/chrome/Icon.svelte";

  let {
    repoId,
    branch,
    commit,
    shortId,
    subject,
    dirty = false,
    busy = false,
    onreset,
    oncancel,
  }: {
    repoId: number;
    branch: string;
    /** The target's full id. */
    commit: string;
    shortId: string;
    subject: string;
    dirty?: boolean;
    busy?: boolean;
    onreset: (mode: ResetChoice) => void;
    oncancel: () => void;
  } = $props();

  let mode = $state<ResetChoice>("mixed");
  let distance = $state<Distance | null>(null);
  let error = $state<string | null>(null);
  let goButton = $state<HTMLButtonElement | null>(null);

  const newer = $derived(distance?.behind ?? 0);
  const ahead = $derived(!!distance && distance.ahead === 0 && distance.behind > 0);
  const waiting = $derived(!distance && !error);

  onMount(async () => {
    try {
      distance = await headDistance(repoId, commit);
      if (ahead && mode === "mixed") {
        mode = "fastForward";
      }
    } catch (err) {
      error = String(err);
    }
    await tick();
    goButton?.focus();
  });

  const FAST_FORWARD = { id: "fastForward", label: "Fast-forward", desc: "Move branch here and update the files, as a pull does; uncommitted changes stay." } as const;
  const MODES: { id: ResetChoice; label: string; desc: string }[] = [
    { id: "soft", label: "Soft", desc: "Move branch here; keep all changes staged in the index." },
    { id: "mixed", label: "Mixed", desc: "Move branch here; keep changes unstaged in the working copy." },
    { id: "hard", label: "Hard", desc: "Move branch here and discard staged and working-copy changes (Ctrl+Z restores them)." },
  ];
  const choices = $derived(ahead ? [FAST_FORWARD, ...MODES] : MODES);
</script>

<Dialog title="Reset {branch} to {shortId}" width={480} hint="Undoable with Ctrl+Z" {oncancel} onsubmit={() => !busy && !waiting && onreset(mode)}>
  <p class="ab">Target: <code>{shortId}</code> {subject}</p>
  {#if error}
    <p role="alert">Couldn't compare {shortId} with {branch}: {error}</p>
  {/if}
  {#each choices as m (m.id)}
    <label class="opt" class:sel={mode === m.id} class:warn={m.id === "hard" && mode === "hard"}>
      <input type="radio" name="reset-mode" value={m.id} bind:group={mode} />
      <div>
        <b>{m.label}</b>
        <span class="ab">{m.desc}</span>
      </div>
    </label>
  {/each}
  {#if newer > 0 && (mode === "soft" || mode === "mixed")}
    <p class="flag">
      {shortId} has {plural(newer, "commit")} that {branch} doesn't. Your files stay as they are now, so committing them would undo {newer === 1 ? "that commit" : "those commits"}.
    </p>
  {/if}
  {#if dirty && mode === "hard"}
    <p class="flag">You have uncommitted changes — Hard reset discards tracked edits (undoable with Ctrl+Z).</p>
  {/if}
  {#snippet actions()}
    <button type="submit" class="pri" bind:this={goButton} disabled={busy || waiting}>
      <span class="run">{mode === "fastForward" ? "Fast-forward" : `Reset (${mode})`} <span class="k"><Icon name="kEnter" /></span></span>
    </button>
  {/snippet}
</Dialog>

<style>
  .opt.warn {
    border-color: var(--bad-ink);
    background: var(--bad);
  }
</style>
