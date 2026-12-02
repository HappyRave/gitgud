<script lang="ts">
  import { launchItems } from "$lib/launch";
  import { pathKey } from "$lib/library/filter";
  import ContextMenu, { type MenuItem } from "./ContextMenu.svelte";
  import Icon from "./Icon.svelte";
  import LockIcon from "./LockIcon.svelte";
  import WindowControls from "./WindowControls.svelte";

  export interface RepoTabInfo {
    path: string;
    name: string;
    dirtyCount: number;
    locksHeld: number;
    opening?: boolean;
  }

  let {
    tabs,
    activePath,
    onselect,
    onclose,
    onadd,
    onquickswitch,
    onpalette,
    onshortcuts,
    onsettings,
    onerror,
  }: {
    tabs: RepoTabInfo[];
    /** `null` when the always-first Library tab is active. */
    activePath: string | null;
    onselect: (path: string | null) => void;
    onclose: (path: string) => void;
    onadd: () => void;
    onquickswitch: () => void;
    onpalette?: () => void;
    onshortcuts?: () => void;
    onsettings?: () => void;
    /** A tab menu action failed (an editor that isn't installed…). */
    onerror?: (message: string) => void;
  } = $props();

  let menu = $state<{ x: number; y: number; items: MenuItem[] } | null>(null);

  function openTabMenu(event: MouseEvent, tab: RepoTabInfo) {
    event.preventDefault();
    const fail = (message: string) => (onerror ? onerror(message) : console.error(message));
    menu = {
      x: event.clientX,
      y: event.clientY,
      items: [...launchItems(tab.path, null, fail), { label: "Close tab", hint: "Ctrl+W", run: () => onclose(tab.path) }],
    };
  }

  const VISIBLE_CAP = 8;
  let overflowOpen = $state(false);
  let overflowWrap = $state<HTMLDivElement | null>(null);

  function onWindowPointerDown(event: PointerEvent) {
    if (overflowOpen && overflowWrap && !overflowWrap.contains(event.target as Node)) {
      overflowOpen = false;
    }
  }

  function onWindowKeydown(event: KeyboardEvent) {
    if (overflowOpen && event.key === "Escape") {
      event.preventDefault();
      overflowOpen = false;
    }
  }

  const visibleTabs = $derived.by(() => {
    if (tabs.length <= VISIBLE_CAP) {
      return tabs;
    }
    const head = tabs.slice(0, VISIBLE_CAP);
    if (activePath && !head.some((t) => pathKey(t.path) === pathKey(activePath))) {
      const active = tabs.find((t) => pathKey(t.path) === pathKey(activePath));
      if (active) {
        return [...head.slice(0, VISIBLE_CAP - 1), active];
      }
    }
    return head;
  });

  const overflowTabs = $derived.by(() => {
    const shown = new Set(visibleTabs.map((t) => pathKey(t.path)));
    return tabs.filter((t) => !shown.has(pathKey(t.path)));
  });

  const isSelected = (path: string) => activePath !== null && pathKey(activePath) === pathKey(path);
</script>

<svelte:window onpointerdown={onWindowPointerDown} onkeydown={onWindowKeydown} />

<nav class="tabs" aria-label="Workspace tabs" data-tauri-drag-region>
  <span class="brand" data-tauri-drag-region>
    <svg width="16" height="16" viewBox="0 0 1024 1024" aria-hidden="true">
      <rect x="44" y="44" width="936" height="936" rx="224" fill="#14181f" stroke="#2a313c" stroke-width="40" />
      <path d="M350 748 V276" stroke="#56b4e9" stroke-width="88" stroke-linecap="round" />
      <path d="M350 748 C350 512 674 512 674 276" fill="none" stroke="#ff8c42" stroke-width="84" stroke-linecap="round" />
      <circle cx="350" cy="748" r="108" fill="#14181f" />
      <circle cx="350" cy="748" r="74" fill="#56b4e9" />
      <circle cx="350" cy="276" r="108" fill="#14181f" />
      <circle cx="350" cy="276" r="74" fill="#2fd3a0" />
      <circle cx="674" cy="276" r="108" fill="#14181f" />
      <circle cx="674" cy="276" r="74" fill="#ff8c42" />
    </svg>
    gitgud
  </span>
  <div class="list" role="tablist" aria-label="Repositories" data-tauri-drag-region>
    <button
      type="button"
      role="tab"
      class="tab lib"
      class:on={activePath === null}
      aria-selected={activePath === null}
      onclick={() => {
        overflowOpen = false;
        onselect(null);
      }}
    >
      <svg class="ic" width="14" height="14" viewBox="0 0 16 16" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linejoin="round">
        <rect x="2" y="2.5" width="3" height="11" />
        <rect x="6" y="4.5" width="3" height="9" />
        <rect x="11.3" y="4.5" width="2.6" height="9" transform="rotate(-15 11.3 13.5)" />
      </svg>
      Library
    </button>

    {#each visibleTabs as tab (pathKey(tab.path))}
      {@const on = isSelected(tab.path)}
      <div class="tabwrap" class:on>
        <button
          type="button"
          role="tab"
          class="tab"
          class:on
          aria-selected={on}
          title={tab.path}
          onclick={() => {
            overflowOpen = false;
            onselect(tab.path);
          }}
          oncontextmenu={(e) => openTabMenu(e, tab)}
        >
          {#if tab.dirtyCount > 0}
            <span class="dot" aria-label="{tab.dirtyCount} uncommitted"></span>
          {/if}
          <span class="nm">{tab.name}</span>
          {#if tab.locksHeld > 0}
            <span class="lk" aria-label="{tab.locksHeld} locks held"><LockIcon size={10} /></span>
          {/if}
        </button>
        <button
          type="button"
          class="bare cls"
          aria-label="Close {tab.name}"
          title="Close tab (Ctrl+W)"
          onclick={() => {
            overflowOpen = false;
            onclose(tab.path);
          }}
        >
          <Icon name="close" />
        </button>
      </div>
    {/each}

    {#if overflowTabs.length > 0}
      <div class="ovwrap" bind:this={overflowWrap}>
        <button
          type="button"
          class="tab ov"
          aria-expanded={overflowOpen}
          aria-label="{overflowTabs.length} more open tabs"
          onclick={() => (overflowOpen = !overflowOpen)}
        >
          +{overflowTabs.length} <Icon name="caret" />
        </button>
        {#if overflowOpen}
          <div class="menu" role="menu" aria-label="More open tabs">
            {#each overflowTabs as tab (pathKey(tab.path))}
              <button
                type="button"
                role="menuitem"
                class="bare mi"
                onclick={() => {
                  overflowOpen = false;
                  onselect(tab.path);
                }}
              >
                <span class="nm">{tab.name}</span>
                {#if tab.dirtyCount > 0}<span class="ab">{tab.dirtyCount}</span>{/if}
              </button>
            {/each}
          </div>
        {/if}
      </div>
    {/if}

    <button type="button" class="bare add" aria-label="New tab" title="Open repository in new tab" onclick={onadd}><Icon name="add" /></button>
  </div>

  <span class="sp" data-tauri-drag-region></span>
  <button type="button" class="bare quick" title="Go to repository (Ctrl+P)" onclick={onquickswitch}>
    Ctrl+P go to repo
  </button>
  {#if onpalette}
    <button type="button" class="bare quick" title="Command palette (Ctrl+K)" onclick={onpalette}>Ctrl+K</button>
  {/if}
  {#if onshortcuts}
    <button type="button" class="bare quick" aria-label="Keyboard shortcuts" title="Keyboard shortcuts (?)" onclick={onshortcuts}
      >?</button
    >
  {/if}
  {#if onsettings}
    <button type="button" class="bare quick" aria-label="Settings" title="Settings (Ctrl+,)" onclick={onsettings}
      ><Icon name="gear" /></button
    >
  {/if}
  <WindowControls />
</nav>

{#if menu}
  <ContextMenu x={menu.x} y={menu.y} items={menu.items} onclose={() => (menu = null)} />
{/if}

<style>
  .tabs {
    display: flex;
    align-items: stretch;
    gap: 2px;
    padding: 0 10px;
    background: var(--bg);
    border-bottom: 1px solid var(--line);
    min-height: 32px;
    user-select: none;
  }
  .brand {
    display: inline-flex;
    align-items: center;
    align-self: center;
    gap: 7px;
    height: 18px;
    padding: 0 12px 0 2px;
    margin-right: 6px;
    border-right: 1px solid var(--line);
    color: var(--fg);
    font: 600 12.5px var(--body);
    letter-spacing: 0.2px;
    white-space: nowrap;
  }
  /* Only the chip itself is a drag region, not its children. */
  .brand svg {
    pointer-events: none;
  }
  .list {
    display: flex;
    align-items: stretch;
    gap: 3px;
    min-width: 0;
    overflow: visible;
    padding-top: 4px;
  }
  /* Tabs hang from the bottom under a 4 px gap; the bottom padding lifts their labels near the bar's
     centre, where the brand, hints and window buttons sit. */
  .tabwrap {
    display: inline-flex;
    align-items: center;
    height: 28px;
    background: var(--bg);
    border: 1px solid transparent;
    border-bottom: 0;
    border-radius: 6px 6px 0 0;
    padding: 0 4px 2px 0;
  }
  .tabwrap.on {
    background: var(--panel);
    border-color: var(--line);
    margin-bottom: -1px;
    padding-bottom: 3px;
  }
  /* The selected tab runs into the view below: cover the bar's bottom border under it, out of flow
     so the bar doesn't grow. */
  .tabwrap.on,
  .tab.lib.on {
    position: relative;
  }
  .tabwrap.on::after,
  .tab.lib.on::after {
    content: "";
    position: absolute;
    left: 0;
    right: 0;
    bottom: -1px;
    height: 1px;
    background: var(--panel);
  }
  .tabwrap:hover:not(.on) {
    background: var(--hover);
  }
  .tab {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: 28px;
    padding: 0 8px 2px 10px;
    border: 1px solid transparent;
    border-bottom: 0;
    border-radius: 6px 6px 0 0;
    background: transparent;
    color: var(--muted);
    font: 500 12px var(--body);
  }
  .tabwrap .tab {
    height: 100%;
    border: 0;
    padding-right: 4px;
    padding-bottom: 0;
  }
  .tab.lib.on {
    background: var(--panel);
    border-color: var(--line);
    margin-bottom: -1px;
    padding-bottom: 3px;
  }
  .tab.on {
    color: var(--fg);
  }
  .ic {
    flex: none;
  }
  .tab:hover:not(.on) {
    color: var(--fg);
  }
  .nm {
    max-width: 150px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .dot {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--l0);
    flex: none;
  }
  .lk {
    font-size: 10.5px;
  }
  .cls {
    font-size: 10.5px;
    color: var(--muted);
    padding: 2px 4px;
    border-radius: 3px;
    opacity: 0.7;
  }
  .cls:hover {
    opacity: 1;
    background: var(--hover);
    color: var(--fg);
  }
  .add {
    padding: 0 8px;
    color: var(--muted);
    border-radius: 4px;
    align-self: center;
    height: 22px;
  }
  .add:hover {
    background: var(--hover);
    color: var(--fg);
  }
  .ovwrap {
    position: relative;
    display: inline-flex;
  }
  .menu {
    position: absolute;
    top: calc(100% + 2px);
    left: 0;
    min-width: 190px;
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 7px;
    box-shadow: 0 10px 28px rgba(0, 0, 0, 0.2);
    padding: 4px;
    z-index: 25;
    display: grid;
    gap: 1px;
  }
  .mi {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 8px;
    padding: 5px 8px;
    border-radius: 4px;
    text-align: left;
  }
  .mi:hover {
    background: var(--hover);
  }
  .sp {
    flex: 1;
    align-self: stretch;
  }
  .quick {
    align-self: center;
    padding: 2px 8px;
    border-radius: 4px;
    color: var(--muted);
    font: 11.5px var(--mono);
  }
  .quick:hover {
    background: var(--hover);
    color: var(--fg);
  }
</style>
