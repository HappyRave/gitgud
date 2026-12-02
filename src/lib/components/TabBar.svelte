<script lang="ts">
  import { untrack } from "svelte";
  import { launchItems } from "$lib/launch";
  import { pathKey } from "$lib/library/filter";
  import { fitTabs, type TabFit } from "$lib/tabFit";
  import ContextMenu, { type MenuItem } from "./ContextMenu.svelte";
  import Icon from "./Icon.svelte";
  import LockIcon from "./LockIcon.svelte";
  import WindowControls from "./WindowControls.svelte";

  const TAB_GAP = 3;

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

  let overflowOpen = $state(false);
  let overflowWrap = $state<HTMLDivElement | null>(null);
  let area = $state<HTMLDivElement | null>(null);
  let hints = $state<HTMLSpanElement | null>(null);
  let fit = $state<TabFit>({ compact: false, folded: [] });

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

  // Folded tabs and the idle hint form stay in the DOM, out of flow, so their widths can be read.
  function measure() {
    // No width yet: not laid out (minimized, or no layout at all), nothing to decide.
    if (!area || !hints || area.clientWidth + hints.offsetWidth === 0) {
      return;
    }
    const width = (selector: string) => area!.querySelector<HTMLElement>(selector)?.offsetWidth ?? 0;
    const next = fitTabs({
      // The gap before the drag spacer is always there.
      room: area.clientWidth + hints.offsetWidth - TAB_GAP,
      hintsWide: hints.querySelector<HTMLElement>(".wide")?.offsetWidth ?? 0,
      hintsCompact: hints.querySelector<HTMLElement>(".compact")?.offsetWidth ?? 0,
      library: width(".tab.lib"),
      add: width(".add"),
      chip: width(".ovwrap"),
      gap: TAB_GAP,
      tabs: [...area.querySelectorAll<HTMLElement>(".tabwrap")].map((el) => ({
        key: el.dataset.key!,
        width: el.offsetWidth,
        selected: el.classList.contains("on"),
      })),
    });
    if (next.compact !== fit.compact || next.folded.join("\n") !== fit.folded.join("\n")) {
      fit = next;
    }
  }

  $effect(() => {
    void tabs;
    void activePath;
    untrack(measure);
  });

  $effect(() => {
    if (!area) {
      return;
    }
    const observer = new ResizeObserver(() => measure());
    observer.observe(area);
    return () => observer.disconnect();
  });

  const folded = $derived(new Set(fit.folded));
  const overflowTabs = $derived(tabs.filter((t) => folded.has(pathKey(t.path))));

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
  <div class="area" bind:this={area} data-tauri-drag-region>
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

      {#each tabs as tab (pathKey(tab.path))}
        {@const on = isSelected(tab.path)}
        {@const hidden = folded.has(pathKey(tab.path))}
        <div class="tabwrap" class:on class:ghost={hidden} data-key={pathKey(tab.path)} inert={hidden} aria-hidden={hidden || undefined}>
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
    </div>

    <div
      class="ovwrap"
      class:ghost={overflowTabs.length === 0}
      inert={overflowTabs.length === 0}
      aria-hidden={overflowTabs.length === 0 || undefined}
      bind:this={overflowWrap}
    >
      <button
        type="button"
        class="bare chip"
        aria-expanded={overflowOpen}
        aria-label="{overflowTabs.length} more open tabs"
        onclick={() => (overflowOpen = !overflowOpen)}
      >
        +{overflowTabs.length}<Icon name="chevronDown" />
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

    <button type="button" class="bare add" aria-label="New tab" title="Open repository in new tab" onclick={onadd}><Icon name="add" /></button>

    <span class="sp" data-tauri-drag-region></span>
  </div>
  <!-- H4: words + keys while every tab fits, icons + keys once a tab would fold. -->
  <span class="hints" bind:this={hints}>
    {#each [false, true] as compact (compact)}
      <span class={compact ? "compact" : "wide"} class:ghost={compact !== fit.compact} inert={compact !== fit.compact} aria-hidden={compact !== fit.compact || undefined}>
        <button type="button" class="bare hb" aria-label="Go to repository (Ctrl+P)" title="Go to repository (Ctrl+P)" onclick={onquickswitch}>
          {#if compact}<Icon name="search" />{:else}<span class="lbl">Repos</span>{/if}<kbd class="kc">Ctrl P</kbd>
        </button>
        {#if onpalette}
          <button type="button" class="bare hb" aria-label="Command palette (Ctrl+K)" title="Command palette, every action (Ctrl+K)" onclick={onpalette}>
            {#if compact}<Icon name="palette" />{:else}<span class="lbl">Commands</span>{/if}<kbd class="kc">Ctrl K</kbd>
          </button>
        {/if}
      </span>
    {/each}
  </span>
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
  /* Tab row: Library, tabs, the "+N" chip and "+"; the empty rest drags the window. */
  .area {
    flex: 1 1 auto;
    min-width: 0;
    display: flex;
    align-items: stretch;
    gap: 3px;
  }
  .list {
    display: flex;
    align-items: stretch;
    gap: 3px;
    min-width: 0;
    /* Tabs never shrink; past what fits they fold into "+N". Only a selected tab wider than the
       window clips. The selected tab still covers the bar's border below. */
    overflow-x: clip;
    padding-top: 4px;
  }
  .brand,
  .tab.lib,
  .tabwrap,
  .ovwrap,
  .add,
  .hints,
  .quick {
    flex: none;
  }
  /* Out of flow and invisible, still measurable: folded tabs, the idle chip and hint form. */
  /* Two classes, so it beats the elements' own `position: relative`. */
  .tabs .ghost {
    position: absolute;
    visibility: hidden;
    pointer-events: none;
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
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  /* Segoe UI's letters sit low in its line box: 1 px down puts the dot on the letters' centre. */
  .dot {
    position: relative;
    top: 1px;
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
  /* × and + share one whole-pixel row (12 px down), between the hints' and the tab names' cap centres;
     centring alone left them on half pixels, 1 px apart. */
  .cls :global(svg),
  .add :global(svg) {
    display: block;
    position: relative;
  }
  .cls :global(svg) {
    top: 0.5px;
  }
  .add :global(svg) {
    top: 1.5px;
  }
  .add:hover {
    background: var(--hover);
    color: var(--fg);
  }
  .ovwrap {
    position: relative;
    display: inline-flex;
    align-self: center;
  }
  .chip {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    height: 22px;
    padding: 0 7px;
    border-radius: 5px;
    background: var(--hover);
    color: var(--fg);
    font: 600 11.5px var(--mono);
  }
  .chip:hover,
  .chip[aria-expanded="true"] {
    background: var(--line);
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
    white-space: nowrap;
  }
  .quick:hover {
    background: var(--hover);
    color: var(--fg);
  }
  .hints,
  .hints > span {
    display: flex;
    align-self: stretch;
    align-items: center;
    gap: 2px;
  }
  .hb {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: 24px;
    padding: 0 6px;
    border-radius: 5px;
    color: var(--muted);
    font: 12px var(--body);
    white-space: nowrap;
  }
  .hb:hover {
    background: var(--hover);
    color: var(--fg);
  }
  .kc {
    display: inline-flex;
    align-items: center;
    height: 16px;
    padding: 0 4px;
    border: 1px solid var(--line);
    border-bottom-width: 2px;
    border-radius: 4px;
    font: 10.5px var(--mono);
    line-height: 1;
    color: var(--muted);
  }
  /* Segoe UI's caps sit low in its line box: a key after a word drops 2 px to share its cap centre. */
  .lbl + .kc {
    position: relative;
    top: 2px;
  }
</style>
