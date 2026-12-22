<script lang="ts">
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
  let active = $state(-1);

  const MAX_ROWS = 100;

  const hits = $derived.by(() => {
    const q = value.trim().toLowerCase();
    const all = q ? suggestions.filter((s) => s.toLowerCase().includes(q)) : suggestions;
    return all.length === 1 && all[0] === value.trim() ? [] : all;
  });
  const shown = $derived(hits.slice(0, MAX_ROWS));

  function pick(s: string) {
    value = s;
    open = false;
  }

  function onKeydown(e: KeyboardEvent) {
    if (!open || shown.length === 0) {
      if (e.key === "ArrowDown") {
        open = true;
        active = 0;
        e.preventDefault();
      }
      return;
    }
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      const step = e.key === "ArrowDown" ? 1 : -1;
      active = (active + step + shown.length) % shown.length;
    } else if (e.key === "Enter" && active >= 0) {
      e.preventDefault();
      pick(shown[active]);
    } else if (e.key === "Escape") {
      e.stopPropagation();
      open = false;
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
      active = -1;
    }}
    onkeydown={onKeydown}
  />
  {#if open && shown.length > 0}
    <ul class="menu" id={listId} role="listbox" aria-label="{label} suggestions">
      {#each shown as s, i (s)}
        <li>
          <button
            type="button"
            tabindex="-1"
            role="option"
            aria-selected={i === active}
            class:on={i === active}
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
    position: relative;
    display: grid;
  }
  .menu {
    position: absolute;
    top: calc(100% + 4px);
    left: 0;
    right: 0;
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
    box-sizing: border-box;
    display: flex;
    align-items: center;
    width: 100%;
    height: 26px;
    padding: 0 10px;
    border-radius: 4px;
    cursor: default;
    white-space: nowrap;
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
