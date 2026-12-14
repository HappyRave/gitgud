<script lang="ts">
  import type { Snippet } from "svelte";
  import { prefs, setDiffLayout, toggleIgnoreWhitespace } from "$lib/prefs.svelte";
  import ContextMenu, { type MenuItem } from "./ContextMenu.svelte";
  import FileName from "./FileName.svelte";
  import Icon from "./Icon.svelte";
  import RowTag from "./RowTag.svelte";
  import ViewSwitch from "./ViewSwitch.svelte";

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
  <FileName {path}>{#if tag}<RowTag text={tag} title="The {tag} changes" />{/if}</FileName>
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
    {#if onexpand}
      <button type="button" class="ghost icon sm" title="Read it over the file lists (double-click a file)" aria-label="Expand the diff" onclick={onexpand}
        ><Icon name="expand" /></button
      >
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
