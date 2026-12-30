<script lang="ts">
  import type { SequencerState } from "$lib/api";
  import Icon from "$lib/components/chrome/Icon.svelte";

  let {
    sequencer,
    busy = false,
    oncontinue,
    onabort,
  }: {
    sequencer: SequencerState;
    busy?: boolean;
    oncontinue: () => void;
    onabort: () => void;
  } = $props();

  const left = $derived(sequencer.conflicts.filter((c) => !c.resolved).length);
  const label = $derived(sequencer.kind === "cherryPick" ? "Cherry-picking" : "Reverting");
</script>

<div class="banner" class:done={left === 0} role="region" aria-label="{label} in progress">
  <span class="ic"><Icon name="commit" /></span>
  <span class="what">
    {label} <b>{sequencer.shortId}</b> "{sequencer.subject}" ·
    {left ? `${left} of ${sequencer.conflicts.length} ${sequencer.conflicts.length === 1 ? "file" : "files"} left` : "resolved"}
  </span>
  <span class="sp"></span>
  <button class:pri={left === 0} disabled={left > 0 || busy} onclick={oncontinue}>Continue</button>
  <button class="bad" disabled={busy} title="Undoable with Ctrl+Z" onclick={onabort}>Abort {sequencer.kind === "cherryPick" ? "cherry-pick" : "revert"}</button>
</div>
