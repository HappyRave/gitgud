<script lang="ts">
  import { onMount, tick, untrack } from "svelte";
  import { hunkHeader, type DiffLine, type FileDiff, type Hunk, type LineSelect } from "$lib/api";
  import type { FetchLfs } from "$lib/lfs/fetch.svelte";
  import { detectLanguage, highlightLine, mergeInline, type StyledSegment } from "$lib/diff/highlight";
  import { counterpart, pairHunkLines, type InlineSpan } from "$lib/diff/intraline";
  import { blockOfHunk, diffRows } from "$lib/diff/rows";
  import { blocks, DrawnBlocks } from "$lib/drawnBlocks.svelte";
  import ImageDiff, { type ImageSide } from "$lib/components/viewers/ImageDiff.svelte";
  import GlyphText from "$lib/components/chrome/GlyphText.svelte";
  import LongText, { LONG_TEXT } from "$lib/components/chrome/LongText.svelte";
  import LfsBinaryCard from "$lib/components/lfs/LfsBinaryCard.svelte";

  export interface LineAction {
    label: string | ((count: number) => string);
    run: (select: LineSelect) => void;
  }

  export interface HunkAction {
    label: string;
    key?: string;
    run: (hunk: Hunk) => void;
    /** Why it can't run here; shown greyed out with this as its title. */
    off?: string;
  }

  let {
    diff,
    hunkActions = [],
    lineActions = [],
    busy = false,
    focused = null,
    images = null,
    split = false,
    active = true,
    onfetchlfs,
  }: {
    /** Side by side instead of unified (Ctrl+D). */
    split?: boolean;
    active?: boolean;
    /** For a binary image: its two versions, shown as an image diff. */
    images?: { before: ImageSide; after: ImageSide } | null;
    diff: FileDiff;
    /** Buttons on each hunk's header row, e.g. "Stage hunk", "Discard hunk". */
    hunkActions?: HunkAction[];
    /** Actions rendered when changed lines inside a hunk are clicked/selected. */
    lineActions?: LineAction[];
    busy?: boolean;
    /** The hunk the keyboard acts on (Alt+↑↓), highlighted and kept in view. */
    focused?: number | null;
    onfetchlfs?: FetchLfs;
  } = $props();

  /** Rows drawn (and highlighted) together; a block far from view is an empty spacer. */
  const BLOCK = 200;
  const ROW_H = 18;

  let scroller = $state<HTMLElement | null>(null);
  let table = $state<HTMLElement | null>(null);
  let selectedHunk = $state<number | null>(null);
  let selectedLines = $state<Set<number>>(new Set());
  let anchorLine = $state<number | null>(null);

  const lang = $derived(detectLanguage(diff.path));
  const rows = $derived(diffRows(diff.hunks, split));
  const rowBlocks = $derived(blocks(rows, BLOCK));
  const blocksShown = new DrawnBlocks();
  /** Intra-line pairs per hunk, worked out when a drawn block first needs them. */
  const pairsByHunk = $derived.by(() => {
    void diff;
    return new Map<number, Map<number, InlineSpan[]>>();
  });

  function pairsOf(h: number): Map<number, InlineSpan[]> {
    let pairs = pairsByHunk.get(h);
    if (!pairs) {
      pairs = pairHunkLines(diff.hunks[h]);
      pairsByHunk.set(h, pairs);
    }
    return pairs;
  }

  $effect(() => {
    void diff;
    selectedHunk = null;
    selectedLines = new Set();
    anchorLine = null;
  });

  $effect(() => {
    void rows;
    untrack(() => blocksShown.reset());
  });

  onMount(() => blocksShown.watch(scroller));

  $effect(() => {
    if (focused === null) {
      return;
    }
    const h = focused;
    // Untracked: a status read brings new rows, and only a new focused hunk may scroll.
    untrack(() => blocksShown.draw(blockOfHunk(rows, h, BLOCK)));
    tick().then(() => table?.querySelector(`tr[data-hunk="${h}"]`)?.scrollIntoView?.({ block: "nearest" }));
  });

  const SIGN = { context: " ", added: "+", removed: "-" } as const;

  function header(h: FileDiff["hunks"][number]) {
    const range = (start: number, len: number) => (len === 1 ? `${start}` : `${start},${len}`);
    return `@@ -${range(h.oldStart, h.oldLines)} +${range(h.newStart, h.newLines)} @@`;
  }

  function clearSelection() {
    selectedHunk = null;
    selectedLines = new Set();
    anchorLine = null;
  }

  /** Space / Enter pick a focused line as a click does. */
  function onLineKey(hIdx: number, lineIdx: number, line: DiffLine, event: KeyboardEvent) {
    if (event.key === " " || event.key === "Enter") {
      event.preventDefault();
      event.stopPropagation();
      onLineClick(hIdx, lineIdx, line, event);
    }
  }

  function onLineClick(hIdx: number, lineIdx: number, line: DiffLine, event: MouseEvent | KeyboardEvent) {
    if (lineActions.length === 0 || line.kind === "context") {
      return;
    }
    if (event.shiftKey) {
      event.preventDefault();
    }
    const hunk = diff.hunks[hIdx];
    const changeable = (idx: number) => hunk.lines[idx]?.kind !== "context";
    if (selectedHunk !== hIdx) {
      selectedHunk = hIdx;
      selectedLines = new Set([lineIdx]);
      anchorLine = lineIdx;
      return;
    }
    const next = new Set(selectedLines);
    if (event.shiftKey && anchorLine !== null) {
      const lo = Math.min(anchorLine, lineIdx);
      const hi = Math.max(anchorLine, lineIdx);
      for (let i = lo; i <= hi; i++) {
        if (changeable(i)) {
          next.add(i);
        }
      }
    } else if (next.has(lineIdx)) {
      next.delete(lineIdx);
      anchorLine = lineIdx;
    } else {
      next.add(lineIdx);
      anchorLine = lineIdx;
    }
    if (next.size === 0) {
      clearSelection();
    } else {
      selectedLines = next;
    }
  }

  function runLineAction(hunk: Hunk, action: LineAction) {
    const lines = [...selectedLines].sort((a, b) => a - b);
    if (lines.length === 0) {
      return;
    }
    action.run({ hunk: hunkHeader(hunk), lines });
    clearSelection();
  }

  function actionLabel(label: LineAction["label"], count: number) {
    return typeof label === "function" ? label(count) : `${label} (${count})`;
  }

  function styledText(text: string, inline?: InlineSpan[]): StyledSegment[] {
    const tokens = highlightLine(text, lang);
    return mergeInline(tokens, inline);
  }
</script>

{#snippet text(line: DiffLine, h: number, index: number)}{#if line.text.length > LONG_TEXT}<LongText
      text={line.text}
      other={counterpart(diff.hunks[h].lines, index)}
    />{:else}{#each styledText(line.text, pairsOf(h).get(index)) as seg, si (si)}<span
        class="tok-{seg.kind}"
        class:chg={seg.changed}>{seg.text}</span
      >{/each}{/if}{/snippet}

{#snippet half(h: number, line: DiffLine | null, index: number | null, num: number | null | undefined)}
  {@const selectable = lineActions.length > 0 && line !== null && line.kind !== "context"}
  {@const sel = index !== null && selectedHunk === h && selectedLines.has(index)}
  {@const click = (e: MouseEvent) => line && index !== null && onLineClick(h, index, line, e)}
  <td class="num" class:selectable class:linesel={sel} onclick={click}>{num ?? ""}</td>
  <td
    class="text half {line ? line.kind : 'none'}"
    class:selectable
    class:linesel={sel}
    role={selectable ? "gridcell" : undefined}
    aria-selected={selectable ? sel : undefined}
    tabindex={selectable ? 0 : undefined}
    onclick={click}
    onkeydown={selectable ? (e) => onLineKey(h, index!, line!, e) : undefined}
    >{#if line && index !== null}{@render text(line, h, index)}{/if}</td
  >
{/snippet}

<section class="diff" class:fill={diff.binary && images} bind:this={scroller} aria-label="Diff of {diff.path}">
  {#if diff.binary && images}
    {#if active}
      <ImageDiff
        before={images.before}
        after={images.after}
        path={diff.path}
        beforeMeta={diff.binaryMeta?.before ?? null}
        afterMeta={diff.binaryMeta?.after ?? null}
        onfetch={onfetchlfs}
      />
    {/if}
  {:else if diff.binary}
    <LfsBinaryCard path={diff.path} meta={diff.binaryMeta ?? null} {busy} onfetch={onfetchlfs} />
  {:else if diff.hunks.length === 0}
    <p class="note">No content changes.</p>
  {:else}
    <table bind:this={table} role={lineActions.length > 0 ? "grid" : undefined}>
      {#each rowBlocks as block, b (b)}
        {#if blocksShown.drawn.has(b)}
          <tbody>
            {#each block as row, r (r)}
              {#if row.kind === "hunk"}
                {@const h = row.hunk}
                {@const hunk = diff.hunks[h]}
                <tr class="hunk" class:focused={focused === h} data-hunk={h}>
                  <td colspan={split ? 4 : 3}>
                    <div class="hbar">
                      <span class="lines">{header(hunk)}</span>
                      <!-- Picked lines take the bar over, so it stays one row and the code doesn't move. -->
                      <span class="hacts">
                        {#if selectedHunk === h && selectedLines.size > 0 && lineActions.length > 0}
                          <button type="button" class="clear-sel xs" disabled={busy} onclick={clearSelection} title="Clear line selection"
                            >Clear ({selectedLines.size})</button
                          >
                          {#each [...lineActions].reverse() as la, ai (ai)}
                            <button type="button" class="line-act xs on" disabled={busy} onclick={() => runLineAction(hunk, la)}
                              >{actionLabel(la.label, selectedLines.size)}</button
                            >
                          {/each}
                        {:else}
                          {#each hunkActions as action (action.label)}
                            <button class="xs" disabled={busy || !!action.off} title={action.off} aria-label="{action.label} {header(hunk)}" onclick={() => action.run(hunk)}
                              ><span class="run">{action.label}{#if action.key && focused === h}{" "}<span class="k" aria-hidden="true"><GlyphText text={action.key} /></span>{/if}</span></button
                            >
                          {/each}
                        {/if}
                      </span>
                    </div>
                  </td>
                </tr>
              {:else if row.kind === "pair"}
                {@const p = row.pair}
                <tr class="pair">
                  {@render half(row.hunk, p.left, p.leftIndex, p.left?.old)}
                  {@render half(row.hunk, p.right, p.rightIndex, p.right?.new)}
                </tr>
              {:else}
                {@const { hunk: h, index: i, line } = row}
                {@const isSel = selectedHunk === h && selectedLines.has(i)}
                {@const canPick = lineActions.length > 0 && line.kind !== "context"}
                <tr
                  class={line.kind}
                  class:selectable={canPick}
                  class:linesel={isSel}
                  aria-selected={canPick ? isSel : undefined}
                  tabindex={canPick ? 0 : undefined}
                  onclick={(e) => onLineClick(h, i, line, e)}
                  onkeydown={canPick ? (e) => onLineKey(h, i, line, e) : undefined}
                >
                  <td class="num">{line.old ?? ""}</td>
                  <td class="num">{line.new ?? ""}</td>
                  <td class="text"><span class="sign">{SIGN[line.kind]}</span>{@render text(line, h, i)}</td>
                </tr>
              {/if}
            {/each}
          </tbody>
        {:else}
          <tbody use:blocksShown.spacer={b}>
            <tr class="spacer"><td colspan={split ? 4 : 3} style:height="{block.length * ROW_H}px"></td></tr>
          </tbody>
        {/if}
      {/each}
    </table>
  {/if}
</section>

<style>
  .diff {
    overflow: auto;
    font: 12px/18px var(--mono);
  }
  .diff:not(.fill) {
    container-type: inline-size;
  }
  .diff.fill {
    display: flex;
    flex: 1;
    min-height: 0;
    overflow: hidden;
    font-family: var(--body);
  }
  .fill >:global(*) {
    flex: 1;
    min-width: 0;
  }
  table {
    border-collapse: collapse;
    width: 100%;
  }
  td {
    padding: 0 6px;
    white-space: pre;
  }
  .num {
    color: var(--muted);
    opacity: 0.75;
    text-align: right;
    user-select: none;
    width: 1%;
  }
  .hunk td {
    height: 28px;
    color: var(--muted);
    background: var(--hover);
    border-block: 1px solid var(--line);
    padding: 0 10px;
  }
  .hunk.focused td {
    box-shadow: inset 3px 0 0 var(--l0);
    color: var(--fg);
  }
  /* As wide as the pane, whatever the code's width, and kept in view while the code scrolls sideways. */
  .hbar {
    position: sticky;
    left: 10px;
    display: flex;
    align-items: center;
    gap: 6px;
    width: calc(100cqw - 20px);
  }
  .lines {
    overflow: hidden;
    text-overflow: ellipsis;
  }
  /* The main action first for the keyboard, rightmost on screen. */
  .hacts {
    flex: none;
    display: flex;
    flex-direction: row-reverse;
    gap: 6px;
    margin-left: auto;
  }
  .added {
    background: var(--add);
  }
  .added .chg {
    background: var(--add-hi);
    border-radius: 2px;
  }
  .half {
    width: 50%;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .half + .num {
    border-left: 1px solid var(--line);
  }
  .half.none {
    /* Tiles of half a line, so rows of any number of lines continue each other's stripes. */
    background: linear-gradient(-45deg, var(--hover) 25%, transparent 25% 50%, var(--hover) 50% 75%, transparent 75%) 0 0 / 0.5lh 0.5lh;
  }
  .added .sign {
    color: var(--add-ink);
  }
  .removed {
    background: var(--del);
  }
  .removed .chg {
    background: var(--del-hi);
    border-radius: 2px;
  }
  .removed .sign {
    color: var(--bad-ink);
  }
  .selectable {
    cursor: default;
  }
  .selectable:focus-visible {
    outline: 2px solid var(--l0);
    outline-offset: -2px;
  }
  tr.linesel > td,
  td.linesel {
    box-shadow: inset 3px 0 0 var(--l0);
    filter: brightness(0.96);
  }
  .sign {
    user-select: none;
    color: var(--muted);
    margin-right: 6px;
  }
  .note {
    color: var(--muted);
    font-family: var(--body);
    padding: 10px;
    margin: 0;
  }
</style>
