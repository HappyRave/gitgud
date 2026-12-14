<script lang="ts">
  import { setViewMode, viewModeFor } from "$lib/prefs.svelte";
  import { viewerFor, type ViewMode, viewModes } from "$lib/viewers/route";

  let { path }: { path: string } = $props();

  const in3d = $derived(["model", "scene"].includes(viewerFor(path) ?? ""));
  const LABEL: Record<ViewMode, string> = $derived({ visual: in3d ? "3D" : "Visual", structure: "Structure", source: "Text" });
  const TITLE: Record<ViewMode, string> = {
    visual: "Show the file in its viewer",
    structure: "Unity's objects and properties, compared",
    source: "The text diff",
  };
  const modes = $derived(viewModes(path));
  const current = $derived(viewModeFor(path));
</script>

{#if modes.length > 1}
  <span class="seg" role="radiogroup" aria-label="View">
    {#each modes as m (m)}
      <button
        type="button"
        class="tbtn"
        role="radio"
        aria-checked={current === m}
        class:on={current === m}
        title={TITLE[m]}
        onclick={() => setViewMode(path, m)}>{LABEL[m]}</button
      >
    {/each}
  </span>
{/if}

<style>
  .seg {
    flex: none;
    font: 500 10.5px var(--body);
  }
  .tbtn {
    padding: 1px 8px;
    color: var(--muted);
  }
  .tbtn.on,
  .tbtn:hover {
    color: var(--fg);
  }
</style>
