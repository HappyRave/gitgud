<script lang="ts">
  import { capFit, snapTop } from "$lib/capFit";
  import { screenScale } from "$lib/screenScale.svelte";
  import type { IconName } from "$lib/icons";
  import { CHANGES_VIEWS, type ChangesView } from "$lib/changes/rows";
  import type { ChangesFilter } from "$lib/changes/state.svelte";
  import Icon from "./Icon.svelte";

  // The chips' row inside its bottom padding (.chips), so each chip is centred on whole device pixels.
  const chipRow = {
    within: () => {
      const s = screenScale.value;
      return (Math.round(24 * s) - Math.round(3 * s)) / s;
    },
  };

  let {
    filter,
    view,
    chips,
    onview,
    views = CHANGES_VIEWS,
    label = "Working copy view",
  }: {
    filter: ChangesFilter;
    view: ChangesView;
    /** File types of the changed files with their counts, most first. */
    chips: [string, number][];
    onview: (view: ChangesView) => void;
    /** The views offered: a commit has no Ticks. */
    views?: readonly ChangesView[];
    label?: string;
  } = $props();

  const LABELS: Record<ChangesView, { label: string; icon: IconName; title: string }> = {
    list: { label: "List", icon: "list", title: "Every changed file, by path" },
    tree: { label: "Tree", icon: "tree", title: "Changed files in their folders" },
    ticks: { label: "Ticks", icon: "ticks", title: "One list: ticked files are staged" },
  };

  let input = $state<HTMLInputElement | null>(null);

  /** Ctrl+F in the working copy. */
  export function focus() {
    input?.focus();
    input?.select();
  }
</script>

<div class="cbar">
  <div class="top">
    <div class="seg" {@attach snapTop} role="radiogroup" aria-label={label}>
      {#each views as v (v)}
        <button
          type="button"
          role="radio"
          aria-checked={view === v}
          class="xs"
          class:on={view === v}
          title={LABELS[v].title}
          onclick={() => onview(v)}><Icon name={LABELS[v].icon} /><span>{LABELS[v].label}</span></button
        >
      {/each}
    </div>
    <label class="field" class:active={filter.text}>
      <Icon name="search" />
      <input
        bind:this={input}
        bind:value={filter.text}
        placeholder="Filter files · fbx, test, *.prefab"
        aria-label="Filter changed files"
        spellcheck="false"
        onkeydown={(e) => {
          if (e.key === "Escape" && filter.active) {
            e.preventDefault();
            e.stopPropagation();
            filter.clear();
          }
        }}
      />
      {#if filter.active}
        <button type="button" class="bare clear" aria-label="Clear filter" title="Clear filter (Esc)" onclick={() => filter.clear()}
          ><Icon name="close" /></button
        >
      {:else}
        <kbd>Ctrl+F</kbd>
      {/if}
    </label>
  </div>
  <div class="chips">
    <div class="scroll" role="group" aria-label="File types">
      {#each chips as [ext, n] (ext)}
        <button
          type="button"
          class="chip xxs"
          {@attach capFit(18, chipRow)}
          class:on={filter.exts.has(ext)}
          aria-pressed={filter.exts.has(ext)}
          onclick={() => filter.toggleExt(ext)}>{ext ? `.${ext}` : "no type"} <b>{n}</b></button
        >
      {/each}
    </div>
  </div>
</div>

<style>
  .cbar {
    flex: none;
    border-bottom: 1px solid var(--line);
  }
  .top {
    display: flex;
    align-items: center;
    gap: 6px;
    height: 30px;
    padding: 0 8px;
  }
  .seg {
    flex: none;
  }
  .field {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 5px;
    height: 22px;
    padding: 0 6px;
    border: 1px solid var(--line);
    border-radius: 5px;
    background: var(--bg);
    color: var(--muted);
  }
  .field:focus-within {
    border-color: var(--l0);
  }
  .field input {
    flex: 1;
    min-width: 0;
    height: 100%;
    padding: 0;
    border: 0;
    outline: none;
    background: transparent;
    color: var(--fg);
    font: 11.5px var(--body);
  }
  .field input::placeholder {
    color: var(--muted);
  }
  kbd {
    flex: none;
    font: 10px var(--mono);
    color: var(--muted);
  }
  .clear {
    flex: none;
    display: grid;
    place-items: center;
    padding: 0 2px;
    color: var(--muted);
  }
  .clear:hover {
    color: var(--fg);
  }
  .chips {
    display: flex;
    align-items: center;
    gap: 6px;
    height: 24px;
    padding: 0 8px 3px;
  }
  .scroll {
    flex: 1;
    min-width: 0;
    display: flex;
    gap: 4px;
    overflow-x: auto;
    scrollbar-width: none;
  }
  .chip {
    flex: none;
    font: 10.5px var(--mono);
  }
  .chip b {
    font-weight: 500;
    color: var(--fg);
  }
</style>
