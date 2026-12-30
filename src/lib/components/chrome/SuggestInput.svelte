<script lang="ts">
  import { PickList } from "$lib/pickList.svelte";

  let {
    value = $bindable(""),
    suggestions,
    label,
    placeholder = "",
    disabled = false,
  }: {
    value?: string;
    suggestions: string[];
    label: string;
    placeholder?: string;
    disabled?: boolean;
  } = $props();

  const listId = $props.id();
  let open = $state(false);

  const MAX_ROWS = 100;

  const hits = $derived.by(() => {
    const q = value.trim().toLowerCase();
    const all = q ? suggestions.filter((s) => s.toLowerCase().includes(q)) : suggestions;
    return all.length === 1 && all[0] === value.trim() ? [] : all;
  });
  const shown = $derived(hits.slice(0, MAX_ROWS));

  /** Nothing is highlighted until an arrow key is used: Enter then submits what was typed. */
  const picks = new PickList(() => shown, pick);
  picks.go(-1);

  function pick(s: string) {
    value = s;
    open = false;
  }

  function onKeydown(e: KeyboardEvent) {
    if (!open || shown.length === 0) {
      if (e.key === "ArrowDown") {
        open = true;
        picks.go(0);
        e.preventDefault();
      }
    } else if (e.key === "Escape") {
      e.stopPropagation();
      open = false;
    } else {
      picks.onkeydown(e);
    }
  }
</script>

<span class="suggest">
  <input
    type="text"
    bind:value
    {disabled}
    {placeholder}
    aria-label={label}
    role="combobox"
    aria-expanded={open && shown.length > 0}
    aria-controls={listId}
    aria-autocomplete="list"
    autocomplete="off"
    onfocus={() => (open = true)}
    onblur={() => (open = false)}
    oninput={() => {
      open = true;
      picks.go(-1);
    }}
    onkeydown={onKeydown}
  />
  {#if open && shown.length > 0}
    <ul class="menu" id={listId} role="listbox" aria-label="{label} suggestions" {@attach picks.follow}>
      {#each shown as s, i (s)}
        <li>
          <button
            type="button"
            tabindex="-1"
            role="option"
            aria-selected={i === picks.at}
            class:on={i === picks.at}
            title={s}
            onmousedown={(e) => e.preventDefault()}
            onclick={() => pick(s)}>{s}</button
          >
        </li>
      {/each}
      {#if hits.length > shown.length}
        <li class="more">{hits.length - shown.length} more · keep typing</li>
      {/if}
    </ul>
  {/if}
</span>

<style>
  .suggest {
    display: grid;
    anchor-name: --suggest;
    anchor-scope: --suggest;
  }
  /* Fixed, so a dialog's scrolling body doesn't cut it. */
  .menu {
    position: fixed;
    position-anchor: --suggest;
    position-try-fallbacks: flip-block;
    top: calc(anchor(bottom) + 4px);
    left: anchor(left);
    right: anchor(right);
    z-index: var(--z-expanded);
    max-height: 220px;
    overflow-y: auto;
    list-style: none;
    margin: 0;
    padding: 4px;
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 7px;
    box-shadow: var(--shadow-pop);
  }
  button {
    border: 0;
    background: transparent;
    font: inherit;
    color: inherit;
    display: flex;
    width: 100%;
    height: 26px;
    padding: 0 10px;
    border-radius: 4px;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  button:hover,
  button.on {
    background: var(--sel);
  }
  .more {
    padding: 4px 10px;
    color: var(--muted);
    font-size: 11px;
  }
</style>
