<script lang="ts">
  import type { Snippet } from "svelte";
  import { prefs, setDiffLayout, toggleIgnoreWhitespace } from "$lib/prefs.svelte";
  import { getViewerSlot } from "$lib/viewers/slot.svelte";
  import type { MenuItem } from "$lib/menu";
  import ContextMenu from "$lib/components/chrome/ContextMenu.svelte";
  import FileName from "$lib/components/chrome/FileName.svelte";
  import Icon from "$lib/components/chrome/Icon.svelte";
  import RowTag from "$lib/components/chrome/RowTag.svelte";
  import ViewSwitch from "$lib/components/chrome/ViewSwitch.svelte";

  let {
    path,
    tag = null,
    text,
    split,
    onhistory,
    onblame,
    onback,
    onexpand,
    actions,
  }: {
    path: string;
    /** A word beside the name, when the name alone doesn't say which diff this is. */
    tag?: string | null;
    /** The text diff is what shows: its layout and whitespace settings apply. */
    text: boolean;
    split: boolean;
    onhistory?: () => void;
    onblame?: () => void;
    /** The diff covers the lists: goes back to them. */
    onback?: () => void;
    /** Gives the diff the lists' room. */
    onexpand?: () => void;
    actions?: Snippet;
  } = $props();

  /** Below this width History and the layout go into the menu. */
  const NARROW = 380;
  let width = $state(0);
  const narrow = $derived(width > 0 && width < NARROW);

  const viewer = getViewerSlot();
  /** One button, a step further each time: over the lists, then the viewer over the whole window. */
  const grow = $derived(
    onexpand
      ? { label: "Expand the diff", title: "Read it over the file lists (double-click a file)", run: onexpand }
      : viewer?.fill
        ? { label: "Fill the window", title: "Fill the window (Esc goes back)", run: viewer.fill }
        : null,
  );

  let menu = $state<{ x: number; y: number } | null>(null);
  const toggleSplit = () => setDiffLayout(split ? "unified" : "split");

  const items = $derived.by(() => {
    const out: MenuItem[] = [];
    if (narrow && onhistory) {
      out.push({ label: "File history", run: onhistory });
    }
    if (onblame) {
      out.push({ label: "Blame", run: onblame });
    }
    if (narrow && text) {
      out.push({ label: "Side by side", hint: "Ctrl+D", checked: split, run: toggleSplit });
    }
    if (text) {
      out.push({ label: "Ignore whitespace", checked: prefs.ignoreWhitespace, run: toggleIgnoreWhitespace });
    }
    return out;
  });
</script>

<div class="fbar" bind:clientWidth={width}>
  {#if onback}
    <button type="button" class="sm" onclick={onback}><Icon name="list" /> <span class="run">Files <span class="k">Esc</span></span></button>
  {/if}
  <FileName {path}
    >{#if tag}<RowTag text={tag} title="The {tag} changes" />{/if}{#if viewer?.facts.length}<span class="facts" title={viewer.facts.map((f) => f.title ?? f.text).join(" · ")}
        >{#each viewer.facts as f, i (i)}{i ? " · " : ""}<span class:changed={f.changed}>{f.text}</span>{/each}</span
      >{/if}</FileName
  >
  <span class="r">
    <ViewSwitch {path} />
    {@render actions?.()}
    {#if !narrow}
      {#if onhistory}
        <button type="button" class="ghost icon sm" title="File history" aria-label="File history" onclick={onhistory}><Icon name="clock" /></button>
      {/if}
      {#if text}
        <button
          type="button"
          class="ghost icon sm"
          class:on={split}
          aria-pressed={split}
          title="Side by side (Ctrl+D)"
          aria-label="Side by side"
          onclick={toggleSplit}><Icon name="swipe" /></button
        >
      {/if}
    {/if}
    {#if grow}
      <button type="button" class="ghost icon sm" title={grow.title} aria-label={grow.label} onclick={grow.run}><Icon name="expand" /></button>
    {/if}
    {#if items.length}
      <button
        type="button"
        class="ghost icon sm"
        title="More"
        aria-label="More for this file"
        aria-haspopup="menu"
        onclick={(e) => {
          const box = e.currentTarget.getBoundingClientRect();
          menu = { x: box.right, y: box.bottom + 2 };
        }}><Icon name="more" /></button
      >
    {/if}
  </span>
</div>

{#if menu}
  <ContextMenu x={menu.x} y={menu.y} right {items} onclose={() => (menu = null)} />
{/if}

<style>
  /* Gives way after the folder, before the name: a name a fraction of a pixel short already shows "…". */
  .facts {
    flex: 0 100000 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    font-size: 11.5px;
  }
  .changed {
    color: var(--warn-ink);
  }
</style>
