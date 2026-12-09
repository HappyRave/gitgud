<script lang="ts">
  import type { IconName } from "$lib/icons";
  import { CHANGES_VIEWS, type ChangesView } from "$lib/changes/rows";
  import type { ChangesFilter } from "$lib/changes/state.svelte";
  import Icon from "./Icon.svelte";

  let {
    filter,
    view,
    chips,
    reviewedCount = 0,
    onview,
  }: {
    filter: ChangesFilter;
    view: ChangesView;
    /** File types of the changed files with their counts, most first. */
    chips: [string, number][];
    reviewedCount?: number;
    onview: (view: ChangesView) => void;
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
    <div class="seg" role="radiogroup" aria-label="Working copy view">
      {#each CHANGES_VIEWS as v (v)}
        <button
          type="button"
          role="radio"
          aria-checked={view === v}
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
          class="chip"
          class:on={filter.exts.has(ext)}
          aria-pressed={filter.exts.has(ext)}
          onclick={() => filter.toggleExt(ext)}>{ext ? `.${ext}` : "no type"} <b>{n}</b></button
        >
      {/each}
    </div>
    {#if view !== "ticks" && (reviewedCount > 0 || filter.hideReviewed)}
      <button
        type="button"
        class="chip tog"
        class:on={filter.hideReviewed}
        aria-pressed={filter.hideReviewed}
        onclick={() => (filter.hideReviewed = !filter.hideReviewed)}>Hide reviewed <b>{reviewedCount}</b></button
      >
    {/if}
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
    display: flex;
    border: 1px solid var(--line);
    border-radius: 5px;
    overflow: hidden;
  }
  .seg button {
    display: flex;
    align-items: center;
    gap: 4px;
    height: 20px;
    padding: 0 7px;
    border: 0;
    border-radius: 0;
    background: transparent;
    color: var(--muted);
    font: 11px var(--body);
  }
  .seg button + button {
    border-left: 1px solid var(--line);
  }
  .seg button:hover {
    color: var(--fg);
  }
  .seg button.on {
    background: var(--sel);
    color: var(--fg);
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
    height: 18px;
    padding: 0 6px;
    border: 1px solid var(--line);
    border-radius: 9px;
    background: transparent;
    color: var(--muted);
    font: 10.5px var(--mono);
    white-space: nowrap;
  }
  .chip b {
    font-weight: 500;
    color: var(--fg);
  }
  .chip:hover {
    border-color: var(--muted);
  }
  .chip.on {
    background: var(--sel);
    border-color: var(--l0);
  }
  .chip.tog {
    font-family: var(--body);
  }
</style>
