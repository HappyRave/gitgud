<script lang="ts">
  import { setViewMode, viewModeFor } from "$lib/prefs.svelte";
  import { viewerFor, type ViewMode, viewModes } from "$lib/viewers/route";
  import Seg from "./Seg.svelte";

  let { path }: { path: string } = $props();

  const in3d = $derived(["model", "scene"].includes(viewerFor(path) ?? ""));
  const LABEL: Record<ViewMode, string> = $derived({ visual: in3d ? "3D" : "Visual", structure: "Structure", source: "Text" });
  const TITLE: Record<ViewMode, string> = {
    visual: "Show the file in its viewer",
    structure: "Unity's objects and properties, compared",
    source: "The text diff",
  };
  const modes = $derived(viewModes(path));
</script>

{#if modes.length > 1}
  <span class="views">
    <Seg
      label="View"
      options={modes.map((value) => ({ value, label: LABEL[value], title: TITLE[value] }))}
      value={viewModeFor(path)}
      onpick={(m) => setViewMode(path, m)}
    />
  </span>
{/if}

<style>
  .views {
    display: flex;
    flex: none;
    font: 500 10.5px var(--body);
  }
  .views :global(.tbtn) {
    padding: 1px 8px;
  }
</style>
