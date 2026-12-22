<script lang="ts">
  import { untrack } from "svelte";
  import { dismissOnOutside } from "$lib/dismiss";
  import { launchItems } from "$lib/launch";
  import { pathKey } from "$lib/library/filter";
  import { fitTabs, type TabFit } from "$lib/tabFit";
  import { FOLD_MS, reducedMotion } from "$lib/motion";
  import { APP_VERSION, BUILD_CHANNEL } from "$lib/version";
  import { chipDot, openWhatsNew } from "$lib/whatsNew.svelte";
  import { grouped, menuPosition, type MenuItem, type OpenMenu } from "$lib/menu";
  import ContextMenu from "./ContextMenu.svelte";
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
    libraryMenu,
    onquickswitch,
    onpalette,
    onshortcuts,
    onsettings,
    onerror,
    whatsNew = "closed",
    onwhatsnew,
    onclosewhatsnew,
  }: {
    /** The What's new tab (R22 W1): not there, there, or the one shown. */
    whatsNew?: "closed" | "open" | "shown";
    onwhatsnew?: () => void;
    onclosewhatsnew?: () => void;
    tabs: RepoTabInfo[];
    /** `null` when the always-first Library tab is active. */
    activePath: string | null;
    onselect: (path: string | null) => void;
    onclose: (path: string) => void;
    onadd: () => void;
    /** The Library tab's menu. */
    libraryMenu?: () => MenuItem[];
    onquickswitch: () => void;
    onpalette?: () => void;
    onshortcuts?: () => void;
    onsettings?: () => void;
    /** A tab menu action failed (an editor that isn't installed…). */
    onerror?: (err: unknown) => void;
  } = $props();

  let menu = $state<OpenMenu | null>(null);

  function openTabMenu(event: MouseEvent, tab: RepoTabInfo) {
    event.preventDefault();
    const fail = onerror ?? console.error;
    menu = {
      ...menuPosition(event),
      title: tab.name,
      items: grouped(launchItems(tab.path, null, fail), [{ label: "Close tab", hint: "Ctrl+W", run: () => onclose(tab.path) }]),
    };
  }

  let overflowOpen = $state(false);
  let area = $state<HTMLDivElement | null>(null);
  let hints = $state<HTMLSpanElement | null>(null);
  let fit = $state<TabFit>({ compact: false, folded: [] });

  let hintWidths = $state<{ wide: number; compact: number } | null>(null);

  // Folded tabs keep their natural width inside a clip that closes to 0, and the idle hint form sits
  // out of flow, so every width can still be read.
  function measure(resized: boolean) {
    // No width yet: not laid out (minimized, or no layout at all), nothing to decide.
    if (!area || !hints || area.clientWidth + hints.offsetWidth === 0) {
      return;
    }
    const width = (selector: string) => area!.querySelector<HTMLElement>(selector)?.offsetWidth ?? 0;
    // R16's shed pieces close a clip around content that keeps its width, so their natural widths
    // read the same mid-transition: natural = now - clip + content.
    const giveBack = (selector: string) => width(`${selector} > *`) - width(selector);
    const close = width(".tabwrap.on .shed > .cls");
    const chevron = width(".chip .shed > *");
    const nm = area.querySelector<HTMLElement>(".tabwrap.on .nm");
    const name = nm?.scrollWidth ?? 0;
    // Hidden hints measure 0: keep the widths they had when shown.
    const wide = hints.querySelector<HTMLElement>(".wide")?.offsetWidth || hintWidths?.wide || 0;
    const compact = hints.querySelector<HTMLElement>(".compact")?.offsetWidth || hintWidths?.compact || 0;
    if (wide !== hintWidths?.wide || compact !== hintWidths?.compact) {
      hintWidths = { wide, compact };
    }
    const hintsHidden = typeof matchMedia === "function" && matchMedia("(max-width: 559px)").matches;
    const next = fitTabs(
      {
        // The gap before the drag spacer is always there.
        room: area.clientWidth + hints.offsetWidth - TAB_GAP,
        hintsWide: hintsHidden ? 0 : wide,
        hintsCompact: hintsHidden ? 0 : compact,
        library: width(".tab.lib") + (whatsNew === "closed" ? 0 : width(".tabwrap.wn") + TAB_GAP),
        add: width(".add"),
        chip: width(".chip") + giveBack(".chip .shed"),
        gap: TAB_GAP,
        tabs: [...area.querySelectorAll<HTMLElement>(".tabwrap[data-key]")].map((el) => {
          const selected = el.classList.contains("on");
          return {
            key: el.dataset.key!,
            width: el.offsetWidth + (selected ? giveBack(".tabwrap.on .shed") + name - (nm?.offsetWidth ?? 0) : 0),
            selected,
          };
        }),
        close,
        chevron,
        name,
      },
      // Only a resize waits for slack before unfolding: new or closed tabs take the plain fit.
      resized ? fit : undefined,
    );
    if (
      next.compact !== fit.compact ||
      !!next.hidden !== !!fit.hidden ||
      next.shed !== fit.shed ||
      next.nameMax !== fit.nameMax ||
      next.folded.join("\n") !== fit.folded.join("\n")
    ) {
      fit = next;
    }
  }

  $effect(() => {
    void tabs;
    void activePath;
    void whatsNew;
    untrack(() => measure(false));
  });

  $effect(() => {
    if (!area) {
      return;
    }
    const observer = new ResizeObserver(() => measure(true));
    observer.observe(area);
    return () => observer.disconnect();
  });

  const folded = $derived(new Set(fit.folded));
  const overflowTabs = $derived(tabs.filter((t) => folded.has(pathKey(t.path))));

  // M2 (lab round 5): the chip slides over a folding tab, gives a bump as it takes one, and its count
  // rolls. While the chip closes it keeps showing the last count.
  let chipCount = $state({ n: 1, prev: null as number | null, up: true });
  let chipOpen = false;
  $effect.pre(() => {
    const n = overflowTabs.length;
    if (n === 0) {
      chipOpen = false;
    } else if (!chipOpen) {
      chipOpen = true;
      chipCount = { n, prev: null, up: true };
    } else if (n !== chipCount.n) {
      chipCount = { n, prev: chipCount.n, up: n > chipCount.n };
    }
  });
  let chip = $state<HTMLButtonElement | null>(null);
  let shownCount = 0;
  $effect(() => {
    const n = overflowTabs.length;
    const before = shownCount;
    shownCount = n;
    if (n > 0 && before > 0 && n !== before && chip && !reducedMotion() && typeof chip.animate === "function") {
      const up = n > before;
      chip.animate([{ transform: "scale(1)" }, { transform: `scale(${up ? 1.14 : 0.9})` }, { transform: "scale(1)" }], {
        duration: FOLD_MS * 0.9,
        delay: up ? FOLD_MS * 0.3 : 0,
        easing: "ease-out",
      });
    }
  });

  const isSelected = (path: string) =>
    whatsNew !== "shown" && activePath !== null && pathKey(activePath) === pathKey(path);

  $effect(() => {
    if (overflowTabs.length === 0) {
      overflowOpen = false;
    }
  });
</script>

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
    <span class="bt">gitgud</span>
    {#if BUILD_CHANNEL === "dev"}
      <button
        type="button"
        class="bare devchip"
        class:fresh={chipDot()}
        title="Dev build {APP_VERSION}"
        aria-label="Dev build {APP_VERSION}: what's new"
        onclick={() => openWhatsNew()}>dev</button
      >
    {/if}
  </span>
  <div class="area" bind:this={area} data-tauri-drag-region>
    <div class="list" class:shedding={fit.shed !== undefined} role="tablist" aria-label="Repositories" data-tauri-drag-region>
      <button
        type="button"
        role="tab"
        class="tab lib"
        title="Library"
        class:on={activePath === null && whatsNew !== "shown"}
        aria-selected={activePath === null && whatsNew !== "shown"}
        oncontextmenu={libraryMenu &&
          ((e) => {
            e.preventDefault();
            menu = { ...menuPosition(e), title: "Library", items: libraryMenu() };
          })}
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
        <span class="lt">Library</span>
      </button>
      {#if whatsNew !== "closed"}
        <div class="tabwrap wn" class:on={whatsNew === "shown"}>
          <button
            type="button"
            role="tab"
            class="tab"
            class:on={whatsNew === "shown"}
            aria-selected={whatsNew === "shown"}
            data-ripple-on=".tabwrap"
            onclick={() => {
              overflowOpen = false;
              onwhatsnew?.();
            }}
            onauxclick={(e) => e.button === 1 && onclosewhatsnew?.()}
          >
            What's new
          </button>
          <button
            type="button"
            class="bare cls"
            aria-label="Close What's new"
            title="Close tab (Ctrl+W)"
            onclick={() => {
              overflowOpen = false;
              onclosewhatsnew?.();
            }}
          >
            <Icon name="close" />
          </button>
        </div>
      {/if}

      {#each tabs as tab (pathKey(tab.path))}
        {@const on = isSelected(tab.path)}
        {@const hidden = folded.has(pathKey(tab.path))}
        <div class="fold" class:out={hidden} inert={hidden} aria-hidden={hidden || undefined}>
        <div class="tabwrap" class:on data-key={pathKey(tab.path)}>
          <button
            type="button"
            role="tab"
            class="tab"
            class:on
            aria-selected={on}
            data-ripple-on=".tabwrap"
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
            <span class="nm" style:max-width={on && fit.nameMax !== undefined ? `${fit.nameMax}px` : null}>{tab.name}</span>
            {#if tab.locksHeld > 0}
              <span class="lk" aria-label="{tab.locksHeld} locks held"><LockIcon size={10} /></span>
            {/if}
          </button>
          <span class="shed" class:off={on && (fit.shed ?? 0) >= 2} inert={on && (fit.shed ?? 0) >= 2}>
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
          </span>
        </div>
        </div>
      {/each}
    </div>

    <div
      class="ovwrap"
      class:out={overflowTabs.length === 0}
      inert={overflowTabs.length === 0}
      aria-hidden={overflowTabs.length === 0 || undefined}
      {@attach dismissOnOutside(() => (overflowOpen = false), { active: () => overflowOpen, preventEscape: true })}
    >
      <span class="ovclip">
        <button
          type="button"
          class="bare chip"
          aria-expanded={overflowOpen}
          aria-label="{overflowTabs.length} more open tabs"
          bind:this={chip}
          onclick={() => (overflowOpen = !overflowOpen)}
        >
          +<span class="count" class:up={chipCount.up}
            >{#key chipCount}<span class="digits" class:roll={chipCount.prev !== null}>{chipCount.n}</span
              >{#if chipCount.prev !== null}<span class="digits leave">{chipCount.prev}</span>{/if}{/key}</span
          ><span class="shed" class:off={(fit.shed ?? 0) >= 3}><span class="chev"><Icon name="chevronDown" /></span></span>
        </button>
      </span>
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

    <span class="shed addshed" class:off={(fit.shed ?? 0) >= 1} inert={(fit.shed ?? 0) >= 1}>
      <button type="button" class="bare add" aria-label="New tab" title="Open repository in new tab" onclick={onadd}><Icon name="add" /></button>
    </span>

    <span class="sp" data-tauri-drag-region></span>
  </div>
  <!-- H4: words + keys while every tab fits, icons + keys once a tab would fold. -->
  <span
    class="hints"
    class:icons={fit.compact}
    class:gone={!!fit.hidden}
    inert={!!fit.hidden}
    aria-hidden={!!fit.hidden || undefined}
    bind:this={hints} style:width={hintWidths ? `${fit.compact ? hintWidths.compact : hintWidths.wide}px` : null}>
    {#each [false, true] as compact (compact)}
      <span class={compact ? "compact" : "wide"} class:idle={compact !== fit.compact} inert={compact !== fit.compact} aria-hidden={compact !== fit.compact || undefined}>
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
    <button type="button" class="bare quick help" aria-label="Keyboard shortcuts" title="Keyboard shortcuts (?)" onclick={onshortcuts}
      >?</button
    >
  {/if}
  {#if onsettings}
    <button type="button" class="bare quick settings" aria-label="Settings" title="Settings (Ctrl+,)" onclick={onsettings}
      ><Icon name="settings" /></button
    >
  {/if}
  <WindowControls />
</nav>

{#if menu}
  <ContextMenu {...menu} onclose={() => (menu = null)} />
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
  /* R22 M1: a dev build says so; the dot waits for its notes to be opened. */
  .devchip {
    position: relative;
    padding: 0 5px;
    border-radius: 4px;
    border: 1px solid color-mix(in srgb, var(--l4) 45%, transparent);
    background: color-mix(in srgb, var(--l4) 18%, transparent);
    color: color-mix(in srgb, var(--l4) 65%, var(--fg));
    font: 600 10px var(--mono);
    letter-spacing: 0.3px;
  }
  .devchip:hover {
    background: color-mix(in srgb, var(--l4) 28%, transparent);
  }
  .devchip.fresh::after {
    content: "";
    position: absolute;
    top: -3px;
    right: -3px;
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--l4);
    box-shadow: 0 0 0 2px var(--bg);
  }
  .tabwrap.wn {
    margin-left: 3px;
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
    min-width: 0;
    /* Tabs never shrink; past what fits they fold into "+N". Only a selected tab wider than the
       window clips. The selected tab still covers the bar's border below. */
    overflow-x: clip;
    padding-top: 4px;
  }
  /* M2: a folding tab keeps its width inside this clip, which closes to 0 while the chip slides
     over it; the cut edge is soft. The gap is a margin so it closes too. */
  .fold {
    display: flex;
    flex: none;
    /* An unfolding tab's clip opens from 0 too, instead of standing at the tab's width at once. */
    min-width: 0;
    margin-left: 3px;
    overflow-x: clip;
    transition:
      width var(--fold),
      margin var(--fold);
  }
  /* A resize can outrun the transition: a folding tab is the one item that shrinks then, so the
     row never clips it hard and its soft edge stays at the chip. */
  .fold.out {
    flex: 0 1 auto;
    min-width: 0;
    width: 0;
    margin-left: 0;
    mask-image: linear-gradient(90deg, #000 calc(100% - 16px), transparent);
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
  .tabwrap:hover:not(.on),
  .tab.lib:hover:not(.on) {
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
    padding-block: 4px;
    margin-block: -4px;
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
    height: 23px;
  }
  .add:hover {
    background: var(--hover);
    color: var(--fg);
  }
  .ovwrap {
    position: relative;
    display: inline-flex;
    align-self: center;
    transition:
      margin var(--fold),
      opacity var(--fold);
  }
  /* Closed, it cancels the row's gap after it: the chip is only ever in the way while it shows. */
  .ovwrap.out {
    margin-right: -3px;
    opacity: 0;
  }
  /* The clip is inside the wrap so the menu below the chip isn't cut. */
  .ovclip {
    display: flex;
    overflow-x: clip;
    transition: width var(--fold);
  }
  .ovwrap.out .ovclip {
    width: 0;
  }
  .chip {
    display: inline-flex;
    align-items: center;
    height: 23px;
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
  .chev {
    display: inline-flex;
    padding-left: 3px;
  }
  /* R16: past the fold, New tab, the selected tab's × and the chip's chevron close up in turn. The
     clip closes; its content keeps its width, so it can still be measured. */
  .shed {
    display: inline-flex;
    align-items: center;
    overflow-x: clip;
    min-width: 0;
    width: auto;
    transition:
      width var(--fold),
      opacity var(--fold),
      margin var(--fold);
  }
  .shed.off {
    width: 0;
    opacity: 0;
    flex-shrink: 1000;
    min-width: 0;
  }
  .list.shedding > .fold:has(> .tabwrap.on),
  .list.shedding > .fold > .tabwrap.on,
  .list.shedding > .fold > .tabwrap.on .tab {
    flex-shrink: 1;
    min-width: 0;
  }
  .shed > :global(*) {
    flex: none;
  }
  /* Closed, it cancels one of the row's gaps around it. */
  .addshed.off {
    margin-left: -3px;
  }
  /* The count rolls: up as tabs fold, down as they come back. */
  .count {
    position: relative;
    display: inline-flex;
    height: 14px;
    line-height: 14px;
    overflow: hidden;
  }
  .digits.roll {
    animation: roll-in-down var(--fold);
  }
  .digits.leave {
    position: absolute;
    left: 0;
    animation: roll-out-down var(--fold) forwards;
  }
  .up .digits.roll {
    animation-name: roll-in-up;
  }
  .up .digits.leave {
    animation-name: roll-out-up;
  }
  @keyframes roll-in-up {
    from {
      transform: translateY(100%);
    }
  }
  @keyframes roll-out-up {
    to {
      transform: translateY(-100%);
    }
  }
  @keyframes roll-in-down {
    from {
      transform: translateY(-100%);
    }
  }
  @keyframes roll-out-down {
    to {
      transform: translateY(100%);
    }
  }
  /* R14: a narrow window keeps the logo, the tabs and the window buttons; Ctrl+P, Ctrl+K, ? and
     Ctrl+, still reach what folds away. */
  .tabs .hints.gone {
    width: 0 !important;
    margin-right: -2px;
    opacity: 0;
    visibility: hidden;
    pointer-events: none;
    transition:
      width var(--fold),
      margin var(--fold),
      opacity var(--fold),
      visibility 0s var(--fold);
  }
  .tabs .brand {
    transition:
      padding var(--fold),
      margin var(--fold);
  }
  .bt,
  .lt {
    width: auto;
    overflow-x: clip;
    text-box: trim-both cap alphabetic;
    opacity: 1;
    visibility: visible;
    transition:
      width var(--fold),
      margin var(--fold),
      opacity var(--fold),
      visibility 0s;
  }
  @media (prefers-reduced-motion: reduce) {
    .digits.roll {
      animation: none;
    }
    .digits.leave {
      display: none;
    }
  }
  .menu {
    position: absolute;
    top: calc(100% + 2px);
    left: auto;
    right: 0;
    min-width: 190px;
    max-width: calc(100vw - 16px);
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 7px;
    box-shadow: var(--shadow-pop);
    padding: 4px;
    z-index: var(--z-strip);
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
  .help,
  .settings {
    width: auto;
    overflow-x: clip;
    opacity: 1;
    visibility: visible;
    transition:
      width var(--fold),
      padding var(--fold),
      margin var(--fold),
      opacity var(--fold),
      visibility 0s,
      translate 0.16s ease-out,
      background-color 80ms,
      color 80ms,
      border-color 80ms;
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
  /* Words and icons cross-fade; the idle form is out of flow, right-aligned, still measurable. */
  .hints {
    position: relative;
    justify-content: flex-end;
    overflow-x: clip;
    visibility: visible;
    transition:
      width var(--fold),
      margin var(--fold),
      opacity var(--fold),
      visibility 0s;
  }
  .hints > span {
    flex: none;
    transition: opacity var(--fold);
  }
  .hints > .idle {
    position: absolute;
    top: 0;
    right: 0;
    bottom: 0;
    opacity: 0;
    pointer-events: none;
  }
  .hb {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: 25px;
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
    display: inline-block;
    align-content: center;
    box-sizing: border-box;
    height: 16px;
    padding: 1px 4px 0;
    border: 1px solid var(--line);
    border-bottom-width: 2px;
    border-radius: 4px;
    font: 10.5px/1 var(--mono);
    color: var(--muted);
    text-box: trim-both cap alphabetic;
  }
  @media (max-width: 559px) {
    .tabs .brand {
      padding-right: 8px;
      margin-right: 2px;
    }
    .bt {
      width: 0;
      margin-left: -7px;
      opacity: 0;
      visibility: hidden;
      transition:
        width var(--fold),
        margin var(--fold),
        opacity var(--fold),
        visibility 0s var(--fold);
    }
    .lt {
      width: 0;
      margin-left: -6px;
      opacity: 0;
      visibility: hidden;
      transition:
        width var(--fold),
        margin var(--fold),
        opacity var(--fold),
        visibility 0s var(--fold);
    }
    .hints {
      width: 0 !important;
      margin-right: -2px;
      opacity: 0;
      visibility: hidden;
      pointer-events: none;
      transition:
        width var(--fold),
        margin var(--fold),
        opacity var(--fold),
        visibility 0s var(--fold);
    }
    .help {
      width: 0;
      min-width: 0;
      padding-inline: 0;
      margin-right: -2px;
      opacity: 0;
      visibility: hidden;
      pointer-events: none;
      transition:
        width var(--fold),
        padding var(--fold),
        margin var(--fold),
        opacity var(--fold),
        visibility 0s var(--fold),
        translate 0.16s ease-out,
        background-color 80ms,
        color 80ms,
        border-color 80ms;
    }
  }
  @media (max-width: 419px) {
    .settings {
      width: 0;
      min-width: 0;
      padding-inline: 0;
      margin-right: -2px;
      opacity: 0;
      visibility: hidden;
      pointer-events: none;
      transition:
        width var(--fold),
        padding var(--fold),
        margin var(--fold),
        opacity var(--fold),
        visibility 0s var(--fold),
        translate 0.16s ease-out,
        background-color 80ms,
        color 80ms,
        border-color 80ms;
    }
  }
</style>
