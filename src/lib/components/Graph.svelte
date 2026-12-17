<script lang="ts">
  import { graphRows, type Row } from "$lib/api";
  import { onMount, tick, untrack } from "svelte";
  import { capFit } from "$lib/capFit";
  import { DEFAULT_THEME, drawGraph, LANE_WIDTH, laneCount, laneVar, MAX_LANES, readTheme } from "$lib/graph/draw";
  import { fitLabels, labelName } from "$lib/graph/labels";
  import { splitMatch } from "$lib/graph/match";
  import { RowStore } from "$lib/graph/rows.svelte";
  import { scrollMarks } from "$lib/graph/scrollMarks";
  import type { FindHits } from "./FindBar.svelte";
  import Icon from "./Icon.svelte";
  import { ROW_HEIGHT, visibleRange } from "$lib/graph/window";
  import { graphEditKey } from "$lib/keys";
  import { prefs } from "$lib/prefs.svelte";
  import { age, fullDate, tinyAge } from "$lib/time";
  import { ReactiveHold } from "$lib/hold.svelte";
  import GlyphText from "./GlyphText.svelte";

  let {
    repoId,
    rowCount,
    selected = $bindable(null),
    onselect,
    oncopy,
    hits = null,
    rows: fetchRows = (start, count) => graphRows(repoId, start, count),
    onedit,
    onmenu,
    onrefs,
    oncompare,
    renaming = null,
    onrename,
    rowsVersion = 0,
    fadedIds = null,
    onopen,
    oncheckout,
  }: {
    /** A double-click on a commit row: check it out. */
    oncheckout?: (row: Row, x: number, y: number) => void;
    /** A click or Enter on a row: a narrow window shows its detail in place of the history. */
    onopen?: () => void;
    /** Bump to drop loaded rows and fetch them again (a new plan preview or rebuilt graph). */
    rowsVersion?: number | string;
    /** Commit OIDs to render faded (e.g. still-on-origin commits after rewrite). */
    fadedIds?: ReadonlySet<string> | null;
    /** The find bar's matches: words marked, a tick in the gutter, a chip on file-only hits. */
    hits?: FindHits | null;
    repoId: number;
    rowCount: number;
    /** Index of the selected row. */
    selected?: number | null;
    /** The selected row once it is loaded, or `null` when the selection is cleared. */
    onselect?: (row: Row | null) => void;
    /** Ctrl+C on a commit row: its full hash. */
    oncopy?: (row: Row) => void;
    /** Where rows come from; a history plan passes its preview. */
    rows?: (start: number, count: number) => Promise<Row[]>;
    /** R / F / D / Shift+E on a commit row (spec §3.4). */
    onedit?: (row: Row, edit: "reword" | "fixup" | "drop" | "plan") => void;
    /** Right-click on a commit row. */
    onmenu?: (row: Row, x: number, y: number) => void;
    /** A click on a row's "+N": the list of its branches and tags, under it. */
    onrefs?: (row: Row, x: number, y: number) => void;
    /** Ctrl+click on a second row: compare the selected row (A) with it (B) (R12). */
    oncompare?: (a: Row, b: Row) => void;
    /** Id of the commit whose subject is being renamed inline (R on the tip). */
    renaming?: string | null;
    /** The new subject on Enter, `null` on Esc. */
    onrename?: (subject: string | null) => void;
  } = $props();

  const REM = 16;
  /** The date's and the hash's column. */
  const COL = 4.5 * REM + 10;

  const store = new RowStore((start, count) => fetchRows(start, count));
  const listId = $props.id();

  let viewport: HTMLDivElement;
  let canvas: HTMLCanvasElement;
  let scrollTop = $state(0);
  let height = $state(0);
  let lanes = $state(1);
  let theme = $state(DEFAULT_THEME);
  let dpr = $state(typeof window !== "undefined" ? window.devicePixelRatio || 1 : 1);

  const rowHeight = $derived(prefs.density === "compact" ? 20 : ROW_HEIGHT);
  const range = $derived(visibleRange(scrollTop, height, rowCount, 10, rowHeight));
  const visible = $derived.by(() => {
    void store.version;
    const rows: { index: number; row: Row }[] = [];
    for (let i = range.start; i < range.end; i++) {
      const row = store.shown(i);
      if (row) {
        rows.push({ index: i, row });
      }
    }
    return rows;
  });
  const graphWidth = $derived(Math.min(lanes, MAX_LANES) * LANE_WIDTH + 8);

  let loadedVersion: number | string = untrack(() => rowsVersion);
  let lastRepoId = untrack(() => repoId);
  $effect(() => {
    if (repoId !== lastRepoId) {
      lastRepoId = repoId;
      lanes = 1;
      store.reset();
    } else if (rowsVersion !== loadedVersion) {
      loadedVersion = rowsVersion;
      store.refresh();
    }
    store.ensure(range);
  });

  const visibleLanes = $derived(visible.reduce((max, { row }) => Math.max(max, laneCount(row.layout)), 1));
  $effect.pre(() => {
    if (visibleLanes > lanes) {
      lanes = visibleLanes;
    }
  });

  let lastW = -1;
  let lastH = -1;
  let lastDpr = -1;

  $effect(() => {
    const ctx = canvas.getContext("2d");
    if (!ctx) {
      console.error("graph canvas has no 2d context");
      return;
    }
    if (graphWidth !== lastW || height !== lastH || dpr !== lastDpr) {
      lastW = graphWidth;
      lastH = height;
      lastDpr = dpr;
      canvas.width = Math.round(graphWidth * dpr);
      canvas.height = Math.round(height * dpr);
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    }
    drawGraph(
      ctx,
      visible.map(({ index, row }) => ({
        index,
        layout: row.layout,
        wip: row.wip,
        ghost: row.after != null || row.proposal != null,
        faded: !!row.faded || !!fadedIds?.has(row.id),
        stash: row.stash != null,
      })),
      scrollTop,
      graphWidth,
      height,
      theme,
      rowHeight,
    );
  });

  $effect(() => {
    void prefs.theme;
    theme = readTheme(document.documentElement);
  });

  // Find hits on the scrollbar, as a browser's find marks them.
  let marks = $state<HTMLCanvasElement | null>(null);
  /** The scrollbar's width; 0 for overlay scrollbars, which get a thin strip instead. */
  let scrollbarW = $state(0);
  const marksW = $derived(scrollbarW || 6);
  const markMetrics = $derived.by(() => {
    if (!hits || height <= 0) {
      return null;
    }
    const tick = Math.max(1, Math.round(dpr));
    const inset = Math.round(scrollbarW * dpr);
    const h = Math.round(height * dpr);
    return { tick, inset, w: Math.round(marksW * dpr), h, ys: scrollMarks(hits.rows.keys(), rowCount, h - 2 * inset, tick) };
  });

  $effect(() => {
    if (!marks || !hits || !markMetrics) {
      return;
    }
    const ctx = marks.getContext("2d");
    if (!ctx) {
      console.error("find marks canvas has no 2d context");
      return;
    }
    // Drawn in whole device pixels so a 1 px tick stays crisp at any display scale.
    const { w, h, tick, inset, ys } = markMetrics;
    const pad = Math.round(2 * dpr);
    if (marks.width !== w) {
      marks.width = w;
    }
    if (marks.height !== h) {
      marks.height = h;
    }
    ctx.clearRect(0, 0, w, h);
    ctx.fillStyle = theme.lanes[4];
    ctx.globalAlpha = 0.8;
    for (const y of ys) {
      ctx.fillRect(pad, inset + y, w - 2 * pad, tick);
    }
    if (hits.current != null) {
      const [y] = scrollMarks([hits.current], rowCount, h - 2 * inset, 2 * tick);
      if (y != null) {
        ctx.globalAlpha = 1;
        ctx.fillRect(0, inset + y, w, 2 * tick);
      }
    }
  });

  let scrollRaf = 0;
  function onViewportScroll() {
    if (scrollRaf) {
      return;
    }
    scrollRaf = requestAnimationFrame(() => {
      scrollRaf = 0;
      scrollTop = viewport.scrollTop;
    });
  }

  onMount(() => {
    height = viewport.clientHeight;
    scrollbarW = viewport.offsetWidth - viewport.clientWidth;
    theme = readTheme(document.documentElement);
    const dark = window.matchMedia?.("(prefers-color-scheme: dark)");
    const retheme = () => (theme = readTheme(document.documentElement));
    dark?.addEventListener("change", retheme);

    let stopDprWatch: (() => void) | undefined;
    const watchDpr = () => {
      stopDprWatch?.();
      const currentDpr = window.devicePixelRatio || 1;
      dpr = currentDpr;
      const mq = window.matchMedia?.(`(resolution: ${currentDpr}dppx)`);
      if (!mq) {
        stopDprWatch = undefined;
        return;
      }
      const onDprChange = () => watchDpr();
      mq.addEventListener("change", onDprChange);
      stopDprWatch = () => mq.removeEventListener("change", onDprChange);
    };
    watchDpr();

    let observer: ResizeObserver | undefined;
    if (typeof ResizeObserver !== "undefined") {
      observer = new ResizeObserver((entries) => {
        const entry = entries[0];
        const measured = entry ? Math.round(entry.contentRect.height) : viewport.clientHeight;
        if (measured <= 0) {
          return;
        }
        height = measured;
        scrollbarW = viewport.offsetWidth - viewport.clientWidth;
      });
      observer.observe(viewport);
    }

    return () => {
      cancelAnimationFrame(scrollRaf);
      scrollRaf = 0;
      dark?.removeEventListener("change", retheme);
      stopDprWatch?.();
      observer?.disconnect();
    };
  });

  let list = $state<HTMLElement | null>(null);

  /** Keyboard focus on the rows (Ctrl+2). */
  export function focus() {
    list?.focus();
  }

  function onClick(event: MouseEvent) {
    if ((event.target as HTMLElement).closest("input")) {
      return;
    }
    const li = (event.target as HTMLElement).closest<HTMLElement>("li[data-index]");
    if (!li) {
      return;
    }
    const index = Number(li.dataset.index);
    if ((event.ctrlKey || event.metaKey) && oncompare && selected !== null && selected !== index) {
      const a = store.get(selected);
      const b = store.get(index);
      if (a && b) {
        oncompare(a, b);
        return;
      }
    }
    select(index);
    onopen?.();
  }

  /** A selected row that wasn't loaded yet: reported once its chunk arrives. */
  let unreported = $state<number | null>(null);

  $effect(() => {
    void store.version;
    if (unreported === null) {
      return;
    }
    const row = store.get(unreported);
    if (row) {
      unreported = null;
      onselect?.(row);
    }
  });

  function select(index: number | null) {
    selected = index;
    const row = index === null ? null : store.get(index);
    unreported = index !== null && !row ? index : null;
    if (row !== undefined || index === null) {
      onselect?.(row ?? null);
    }
  }

  /** Selects row `index` and scrolls it to the middle of the view (find, Ctrl+F). */
  export function reveal(index: number) {
    select(index);
    const top = index * rowHeight;
    if (top < viewport.scrollTop || top + rowHeight > viewport.scrollTop + height) {
      viewport.scrollTop = Math.max(0, top - height / 2);
      scrollTop = viewport.scrollTop;
    }
  }

  /** A row edits can act on: a real commit (not WIP, ghost, proposal, or stash). */
  const editable = (row: Row | undefined): row is Row =>
    !!row && !row.wip && row.after == null && row.stash == null && row.proposal == null;

  function onContextMenu(event: MouseEvent) {
    const li = (event.target as HTMLElement).closest<HTMLElement>("li[data-index]");
    const index = li ? Number(li.dataset.index) : null;
    const row = index === null ? undefined : store.get(index);
    if (!onmenu || !row || row.after != null) {
      return;
    }
    event.preventDefault();
    select(index);
    onmenu(row, event.clientX, event.clientY);
  }

  function onDoubleClick(event: MouseEvent) {
    const li = (event.target as HTMLElement).closest<HTMLElement>("li[data-index]");
    const row = li ? store.get(Number(li.dataset.index)) : undefined;
    if (oncheckout && editable(row) && !(event.target as HTMLElement).closest("input")) {
      oncheckout(row, event.clientX, event.clientY);
    }
  }

  let renameInput = $state<HTMLInputElement | null>(null);
  /** The subject as typed so far: a refreshed graph can move the commit to another row, with a new field. */
  let renameText = $state<string | null>(null);
  $effect(() => {
    if (renaming !== null && renameInput) {
      renameInput.focus();
      if (untrack(() => renameText) === null) {
        renameInput.select();
      }
    }
  });

  function endRename(subject: string | null) {
    renameText = null;
    onrename?.(subject);
  }

  /** Leaving the field cancels, unless the field itself went away with its row. */
  function onRenameBlur(event: FocusEvent) {
    const field = event.currentTarget;
    tick().then(() => {
      if (field === renameInput && document.activeElement !== field) {
        endRename(null);
      }
    });
  }

  function onRenameKey(event: KeyboardEvent) {
    event.stopPropagation();
    if (event.key === "Enter") {
      event.preventDefault();
      endRename(renameInput?.value ?? "");
    } else if (event.key === "Escape") {
      event.preventDefault();
      endRename(null);
      list?.focus();
    }
  }

  function onKey(event: KeyboardEvent) {
    if (event.key === "Escape") {
      if (selected !== null) {
        event.stopPropagation();
        select(null);
      }
      return;
    }
    if (event.key === "Enter" && selected !== null && onopen) {
      event.preventDefault();
      onopen();
      return;
    }
    const edit = graphEditKey(event);
    if (edit && onedit && selected !== null) {
      const row = store.get(selected);
      if (editable(row)) {
        event.preventDefault();
        onedit(row, edit);
      }
      return;
    }
    if (event.ctrlKey && !event.shiftKey && !event.altKey && !event.metaKey && event.key.toLowerCase() === "c" && selected !== null) {
      const row = store.get(selected);
      if (row && !row.wip) {
        event.preventDefault();
        oncopy?.(row);
      }
      return;
    }
    if (rowCount === 0) {
      return;
    }
    const page = Math.max(1, Math.floor(height / rowHeight) - 1);
    let next: number | null = null;
    if (event.key === "ArrowDown") {
      next = Math.min(rowCount - 1, Math.max(0, (selected ?? -1) + 1));
    } else if (event.key === "ArrowUp") {
      next = Math.min(rowCount - 1, Math.max(0, (selected ?? 1) - 1));
    } else if (event.key === "PageDown") {
      next = Math.min(rowCount - 1, Math.max(0, (selected ?? 0) + page));
    } else if (event.key === "PageUp") {
      next = Math.min(rowCount - 1, Math.max(0, (selected ?? page) - page));
    } else if (event.key === "Home") {
      next = 0;
    } else if (event.key === "End") {
      next = rowCount - 1;
    }
    if (next === null) {
      return;
    }
    event.preventDefault();
    select(next);
    const top = next * rowHeight;
    if (top < viewport.scrollTop) {
      viewport.scrollTop = top;
    } else if (top + rowHeight > viewport.scrollTop + height) {
      viewport.scrollTop = top + rowHeight - height;
    }
    scrollTop = viewport.scrollTop;
  }

  // R14: columns give way as the history narrows: hash, then author, then long dates. R15: with
  // hysteresis, each column closing up as it goes.
  let paneWidth = $state(1000);
  const colHolds = {
    id: new ReactiveHold(560, () => paneWidth),
    author: new ReactiveHold(440, () => paneWidth),
    tiny: new ReactiveHold(340, () => paneWidth),
  };
  const noId = $derived(colHolds.id.value);
  const noAuthor = $derived(colHolds.author.value);
  const tiny = $derived(colHolds.tiny.value);
  /** What the columns (as in `.row`'s tracks) leave for the labels and the message. */
  const subjectWidth = $derived(
    paneWidth - graphWidth - 10 - (noId ? 0 : COL) - (noAuthor ? 0 : 8 * REM + 10) - (tiny ? 2.2 * REM + 10 : COL),
  );
</script>

<div
  class="graph"
  class:no-id={noId}
  class:no-author={noAuthor}
  class:tiny
  style:--row-h="{rowHeight}px"
  bind:clientWidth={() => paneWidth, (w) => w > 0 && (paneWidth = w)}
>
  {#if store.error}
    <p role="alert" class="failed">{store.error}</p>
  {/if}
  <canvas bind:this={canvas} style:width="{graphWidth}px" style:height="{height}px" aria-hidden="true"></canvas>
  {#if hits?.rows.size}
    <canvas bind:this={marks} class="marks" style:width="{marksW}px" style:height="{height}px" aria-hidden="true"></canvas>
  {/if}
  <div class="viewport" bind:this={viewport} onscroll={onViewportScroll}>
    <ul
      bind:this={list}
      class="rows"
      role="listbox"
      aria-label="Commits"
      aria-activedescendant={selected != null ? `${listId}-row-${selected}` : undefined}
      tabindex="0"
      style:height="{rowCount * rowHeight}px"
      onclick={onClick}
      ondblclick={onDoubleClick}
      onmousedown={(e) => e.detail > 1 && !(e.target as HTMLElement).closest("input") && e.preventDefault()}
      onkeydown={onKey}
      oncontextmenu={onContextMenu}
    >
      {#each visible as { index, row } (index)}
        {@const dated = !row.wip && !row.after}
        <li
          id="{listId}-row-{index}"
          class="row"
          role="option"
          data-index={index}
          class:wip={row.wip}
          class:ghost={row.after != null || row.proposal != null}
          class:faded={!!row.faded || !!fadedIds?.has(row.id)}
          class:selected={selected === index}
          class:hit={hits?.rows.has(index)}
          class:current={hits?.current === index}
          aria-selected={selected === index}
          aria-setsize={rowCount}
          aria-posinset={index + 1}
          style:top="{index * rowHeight}px"
          style:padding-left="{graphWidth}px"
        >
          <span class="subject">
            {#if row.labels.length}
              {@const { shown, more } = fitLabels(row.labels, subjectWidth)}
              {#each shown as { label, text } (`${label.kind}:${labelName(label)}`)}
                {@const current = label.kind === "branch" && label.current}
                <span
                  class="label {label.kind}"
                  {@attach capFit(18, { within: () => rowHeight })}
                  class:current
                  style:--lane={laneVar(row.layout.node)}
                  title={current ? `${labelName(label)} · current branch` : labelName(label)}>{text}</span
                >
              {/each}
              {#if more.length}
                <button
                  type="button"
                  class="bare label more"
                  tabindex="-1"
                  {@attach capFit(18, { within: () => rowHeight })}
                  title="{more.slice(0, 10).map(labelName).join('\n')}{more.length > 10 ? `\n… ${more.length - 10} more` : ''}"
                  aria-label="{row.labels.length} refs on this commit"
                  aria-haspopup="menu"
                  disabled={!onrefs}
                  onclick={(event) => {
                    event.stopPropagation();
                    const r = event.currentTarget.getBoundingClientRect();
                    onrefs?.(row, r.left, r.bottom + 2);
                  }}
                  ondblclick={(event) => event.stopPropagation()}>+{more.length}</button
                >
              {/if}
            {/if}
            {#if renaming !== null && renaming === row.id && !row.wip && row.after == null}
              <input
                bind:this={renameInput}
                class="rename"
                aria-label="New commit subject"
                value={untrack(() => renameText) ?? row.subject}
                oninput={(e) => (renameText = e.currentTarget.value)}
                onkeydown={onRenameKey}
                onblur={onRenameBlur}
              />
              <span class="tag">Enter save · Esc cancel</span>
            {:else}
              {@const hit = hits?.rows.get(index)}
              {#if hit}
                {@const m = splitMatch(row.subject, hits!.query)}
                <span class="text">{m.before}{#if m.mark}<mark>{m.mark}</mark>{/if}{m.after}</span>
                {#if hit === "file"}<span class="filehit" title="A file this commit changed matches “{hits!.query}”"><Icon name="file" />file</span>{/if}
              {:else}
                <span class="text">{row.subject}</span>
              {/if}
              {#if row.after}<span class="tag"><GlyphText text={row.after} /></span>{/if}
            {/if}
          </span>
          <span class="author">{row.wip ? "" : row.author}</span>
          <span class="date" title={dated ? fullDate(row.time) : undefined}
            >{#if dated}<span class="long" aria-hidden={tiny || undefined}>{age(row.time)}</span><span class="short" aria-hidden={!tiny || undefined}
                >{tinyAge(row.time)}</span
              >{/if}</span
          >
          <span class="id">{row.wip ? "" : row.shortId}</span>
        </li>
      {/each}
    </ul>
  </div>
</div>

<style>
  .graph {
    position: relative;
    height: 100%;
    min-height: 0;
  }
  /* Every row keeps four tracks; a folded column's track closes to 0 (the 10 px before each column is
     its own padding, so nothing is left behind) and the long date cross-fades into the short one. */
  .no-id .row {
    grid-template-columns: minmax(0, 1fr) minmax(0, calc(8rem + 10px)) calc(4.5rem + 10px) 0px;
  }
  .no-author .row {
    grid-template-columns: minmax(0, 1fr) minmax(0, 0px) calc(4.5rem + 10px) 0px;
  }
  .no-author.tiny .row {
    grid-template-columns: minmax(0, 1fr) minmax(0, 0px) calc(2.2rem + 10px) 0px;
  }
  .no-id .id,
  .no-author .author {
    opacity: 0;
  }
  /* Over the rows: in the flow it would push them off their lanes. */
  .failed {
    position: absolute;
    inset: auto 0 0;
    z-index: calc(var(--z-sticky) + 1);
    margin: 0;
    padding: 6px 10px;
    background: var(--panel);
    border-top: 1px solid var(--line);
    color: var(--bad-ink);
  }
  .date {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
  }
  .long,
  .short {
    grid-area: 1 / 1;
    transition: opacity var(--fold);
  }
  .short {
    justify-self: end;
    opacity: 0;
  }
  .tiny .long {
    opacity: 0;
  }
  .tiny .short {
    opacity: 1;
  }
  canvas {
    position: absolute;
    top: 0;
    left: 0;
    pointer-events: none;
    z-index: var(--z-sticky);
  }
  canvas.marks {
    left: auto;
    right: 0;
    z-index: calc(var(--z-sticky) + 1);
  }
  .viewport {
    height: 100%;
    overflow-y: auto;
  }
  .rows {
    position: relative;
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .rows:focus {
    outline: none;
  }
  .rows:focus-visible .row.selected {
    box-shadow: inset 2px 0 0 var(--l0);
  }
  /* No selected row to mark: the pane shows the focus. */
  .viewport:has(.rows:focus-visible):not(:has(.row.selected)) {
    outline: 2px solid var(--l0);
    outline-offset: -2px;
  }
  .row {
    position: absolute;
    left: 0;
    right: 0;
    height: var(--row-h, 24px);
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, calc(8rem + 10px)) calc(4.5rem + 10px) calc(4.5rem + 10px);
    transition: grid-template-columns var(--fold);
    padding-right: 10px;
    align-items: center;
    white-space: nowrap;
    cursor: default;
  }
  .row:hover {
    background: var(--hover);
  }
  .row.selected {
    background: var(--sel);
  }
  /* Find: only the matched letters are marked, with a tick at the row's left edge; the current match fills in. */
  .row.hit::before {
    content: "";
    position: absolute;
    left: 0;
    top: 5px;
    bottom: 5px;
    width: 3px;
    border-radius: 0 2px 2px 0;
    background: var(--l4);
  }
  .row.current::before {
    width: 4px;
  }
  mark {
    color: inherit;
    background: color-mix(in srgb, var(--l4) 26%, transparent);
    box-shadow: 0 0 0 1px color-mix(in srgb, var(--l4) 45%, transparent);
    border-radius: 2px;
  }
  .current mark {
    color: #1b2330;
    background: var(--l4);
    box-shadow: none;
  }
  .filehit {
    flex: none;
    display: inline-flex;
    align-items: center;
    gap: 3px;
    font: 10.5px var(--mono);
    border: 1px solid color-mix(in srgb, var(--l4) 55%, transparent);
    border-radius: 3px;
    padding: 0 4px;
  }
  .current .filehit {
    color: #1b2330;
    background: var(--l4);
    border-color: var(--l4);
  }
  .wip .text {
    font-style: italic;
    color: var(--muted);
  }
  .ghost .text {
    font-style: italic;
  }
  .faded > * {
    opacity: 0.45;
  }
  .tag {
    flex: none;
    font: 10px var(--mono);
    color: var(--muted);
    border: 1px dashed var(--line);
    border-radius: 3px;
    padding: 0 4px;
  }
  .rename {
    flex: 1 1 auto;
    min-width: 170px;
    height: 18px;
    padding: 0 4px;
    font: inherit;
    border: 1.5px solid var(--l0);
    border-radius: 3px;
    background: var(--panel);
    color: var(--fg);
  }
  .subject {
    display: flex;
    align-items: center;
    gap: 5px;
    min-width: 0;
    overflow: hidden;
  }
  .text,
  .author {
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .author,
  .date,
  .id {
    color: var(--muted);
    font-size: 11.5px;
    min-width: 0;
    overflow: hidden;
    padding-left: 10px;
    transition: opacity var(--fold);
  }
  .id {
    font-family: var(--mono);
    text-align: right;
  }
  .label {
    flex: none;
    padding: 0 5px;
    border-radius: 3px;
    border: 1px solid currentColor;
    font: 600 10.5px/12px var(--mono);
    color: var(--lane);
  }
  .label.current {
    background: var(--lane);
    border-color: transparent;
    color: var(--panel);
  }
  .label.current::before {
    content: "";
    display: inline-block;
    width: 11px;
    height: 11px;
    margin-right: 3px;
    vertical-align: -1.5px;
    background: currentColor;
    /* the check icon of $lib/icons */
    mask: url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 11 11'%3E%3Cpath d='M1.5 6L4.2 8.7L9.5 2.8' fill='none' stroke='black' stroke-linecap='round' stroke-linejoin='round'/%3E%3C/svg%3E")
      no-repeat;
  }
  .label.remote {
    opacity: 0.75;
    font-weight: 400;
  }
  .label.tag {
    border-style: dashed;
    color: var(--muted);
  }
  .label.more {
    color: var(--muted);
    border: 1px solid var(--line);
    cursor: default;
  }
  .label.more:hover:not(:disabled) {
    color: var(--fg);
    background: var(--hover);
  }
  .label.head {
    background: var(--warn);
    color: var(--warn-ink);
    border-color: transparent;
  }
  .label.stash {
    border-style: dashed;
    color: var(--l3);
  }
  .label.proposal {
    border-style: dashed;
    color: var(--l0);
  }
</style>
