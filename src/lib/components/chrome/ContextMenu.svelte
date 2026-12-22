<script lang="ts" module>
  export interface MenuItem {
    label: string;
    hint?: string;
    /** Opens a page in the browser: drawn with the external-link icon. */
    external?: boolean;
    disabled?: boolean;
    /** Why the entry can't run now: greyed, with the reason in its hint's place. */
    why?: string | null;
    /** A setting the entry turns on and off, or one choice of several: drawn with a tick while on. */
    checked?: boolean;
    /** Opens a new group: a line above it. */
    group?: boolean;
    /** Takes something away: drawn in red. */
    danger?: boolean;
    /** A menu of the entry's own, shown in this one's place by a right-click, or a click when there is no `run`. */
    opens?: () => MenuContent;
    run?: () => void;
  }

  /** A menu's entries, under what they act on. */
  export interface MenuContent {
    title?: string;
    detail?: string;
    items: MenuItem[];
  }

  export interface OpenMenu extends MenuContent {
    x: number;
    y: number;
  }

  /** Where a `contextmenu` event opens its menu: at the pointer, or under the row for Shift+F10 and the menu key. */
  export function menuPosition(event: MouseEvent): { x: number; y: number } {
    if (event.clientX !== 0 || event.clientY !== 0) {
      return { x: event.clientX, y: event.clientY };
    }
    const rect = (event.currentTarget as HTMLElement).getBoundingClientRect();
    return { x: rect.left + 16, y: rect.bottom };
  }

  /** The groups one after the other, a line between them; empty ones leave no line. */
  export function grouped(...groups: MenuItem[][]): MenuItem[] {
    return groups
      .filter((g) => g.length)
      .flatMap((g, i) => (i ? [{ ...g[0], group: true }, ...g.slice(1)] : g));
  }
</script>

<script lang="ts">
  import { onMount, tick } from "svelte";
  import Icon from "./Icon.svelte";
  import GlyphText from "./GlyphText.svelte";

  let {
    x,
    y,
    right = false,
    up = false,
    title,
    detail,
    items,
    onclose,
  }: {
    x: number;
    y: number;
    /** `x` is the menu's right edge, for a menu under a button at the right of its bar. */
    right?: boolean;
    /** `y` is the menu's bottom edge, for a menu over a button at the bottom of its pane. */
    up?: boolean;
    title?: string;
    detail?: string;
    items: MenuItem[];
    onclose: () => void;
  } = $props();

  let menu = $state<HTMLElement | null>(null);
  let pos = $state<{ x: number; y: number } | null>(null);

  /** The menus opened from this one's entries, the last one showing. */
  let opened = $state.raw<MenuContent[]>([]);
  const shown = $derived<MenuContent>(opened.at(-1) ?? { title, detail, items });
  const ticks = $derived(shown.items.some((i) => i.checked !== undefined));

  async function show(menus: MenuContent[]) {
    opened = menus;
    pos = null;
    await tick();
    clampPosition();
    focusFirst();
  }

  function choose(item: MenuItem) {
    if (!item.run && item.opens) {
      void show([...opened, item.opens()]);
      return;
    }
    onclose();
    item.run?.();
  }

  const left = $derived(pos?.x ?? x);
  const top = $derived(pos?.y ?? y);

  function clampPosition() {
    if (!menu) {
      return;
    }
    const rect = menu.getBoundingClientRect();
    const pad = 4;
    const maxX = Math.max(pad, window.innerWidth - rect.width - pad);
    const maxY = Math.max(pad, window.innerHeight - rect.height - pad);
    pos = {
      x: Math.max(pad, Math.min(right ? x - rect.width : x, maxX)),
      y: Math.max(pad, Math.min(up ? y - rect.height : y, maxY)),
    };
  }

  const focusFirst = () => menu?.querySelector<HTMLButtonElement>("button:not(:disabled)")?.focus();

  onMount(() => {
    const from = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    clampPosition();
    focusFirst();
    window.addEventListener("keydown", onKeydown, { capture: true });
    return () => {
      window.removeEventListener("keydown", onKeydown, { capture: true });
      // Unless the entry that ran, or a click elsewhere, put the focus somewhere.
      if (document.activeElement === document.body || menu?.contains(document.activeElement)) {
        from?.focus({ preventScroll: true });
      }
    };
  });

  function onKeydown(event: KeyboardEvent) {
    if (event.key === "Escape" || (event.key === "ArrowLeft" && opened.length)) {
      event.preventDefault();
      event.stopPropagation();
      if (opened.length) {
        void show(opened.slice(0, -1));
      } else {
        onclose();
      }
      return;
    }
    const buttons = [...(menu?.querySelectorAll<HTMLButtonElement>("button:not(:disabled)") ?? [])];
    const at = buttons.indexOf(document.activeElement as HTMLButtonElement);
    const letter = event.key.length === 1 && event.key !== " " && !event.ctrlKey && !event.altKey && !event.metaKey;
    let next: HTMLButtonElement | undefined;
    if (event.key === "ArrowDown") {
      next = buttons[(at + 1) % buttons.length];
    } else if (event.key === "ArrowUp") {
      next = buttons[(Math.max(at, 0) + buttons.length - 1) % buttons.length];
    } else if (event.key === "Home") {
      next = buttons[0];
    } else if (event.key === "End") {
      next = buttons.at(-1);
    } else if (letter) {
      const starts = (b: HTMLButtonElement) => b.textContent?.trim().toLowerCase().startsWith(event.key.toLowerCase());
      next = [...buttons.slice(at + 1), ...buttons.slice(0, at + 1)].find(starts);
    } else {
      return;
    }
    event.preventDefault();
    event.stopPropagation();
    next?.focus();
  }

  function onPointerDown(event: PointerEvent) {
    if (menu && !menu.contains(event.target as Node)) {
      onclose();
    }
  }
</script>

<svelte:window onpointerdown={onPointerDown} onblur={onclose} />

<div class="menu" role="menu" aria-label={shown.title} bind:this={menu} style:left="{left}px" style:top="{top}px">
  {#if shown.title}
    <div class="head" title={shown.detail ? `${shown.title} · ${shown.detail}` : shown.title}><b>{shown.title}</b>{#if shown.detail}&nbsp;· {shown.detail}{/if}</div>
    <hr />
  {/if}
  {#each shown.items as item, i (i)}
    {#if item.group}<hr />{/if}
    <button
      class="bare"
      class:danger={item.danger}
      role={item.checked === undefined ? "menuitem" : "menuitemcheckbox"}
      aria-checked={item.checked}
      disabled={item.disabled || !!item.why}
      aria-haspopup={item.opens && !item.run ? "menu" : undefined}
      onclick={() => choose(item)}
      oncontextmenu={(event) => {
        event.preventDefault();
        event.stopPropagation();
        if (item.opens) {
          void show([...opened, item.opens()]);
        }
      }}
    >
      {#if ticks}<span class="tick">{#if item.checked}<Icon name="check" />{/if}</span>{/if}<span>{item.label}{#if item.external}&nbsp;<Icon name="external" />{/if}</span>
      {#if item.why}<span class="why">{item.why}</span>{:else if item.hint}<span class="k"><GlyphText text={item.hint} /></span>{/if}
      {#if item.opens && !item.run}<span class="go" class:far={!item.hint && !item.why}><Icon name="chevronRight" /></span>{/if}
    </button>
  {/each}
</div>

<style>
  .menu {
    position: fixed;
    z-index: var(--z-menu);
    min-width: 200px;
    padding: 4px;
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 7px;
    box-shadow: var(--shadow-pop);
    display: grid;
    max-height: calc(100vh - 8px);
    overflow-y: auto;
  }
  /* A long name is cut at 260 px, or at the entries' width when they ask for more. */
  .head {
    box-sizing: border-box;
    max-width: 260px;
    min-width: 100%;
    padding: 4px 10px 3px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font: 11px var(--mono);
    color: var(--muted);
  }
  .head b {
    color: var(--fg);
  }
  hr {
    width: 100%;
    margin: 4px 0;
    border: 0;
    border-top: 1px solid var(--line);
  }
  button {
    display: flex;
    gap: 12px;
    align-items: center;
    height: 26px;
    padding: 0 10px;
    border-radius: 4px;
    white-space: nowrap;
    cursor: default;
  }
  button:hover:not(:disabled),
  button:focus-visible {
    background: var(--sel);
    outline: none;
  }
  .danger {
    color: var(--bad-ink);
  }
  button:disabled {
    color: var(--muted);
  }
  .tick {
    flex: none;
    width: 11px;
    margin-right: -4px;
    color: var(--l0);
  }
  .k {
    margin-left: auto;
    font: 10.5px var(--mono);
    color: var(--muted);
  }
  .go {
    margin: 0 -4px 0 -6px;
    color: var(--muted);
  }
  .go.far {
    margin-left: auto;
  }
  .why {
    margin-left: auto;
    font-size: 11px;
    font-style: italic;
  }
</style>
