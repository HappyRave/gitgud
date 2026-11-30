<script lang="ts">
  import { onDestroy, tick, untrack } from "svelte";
  import type { PDFDocumentProxy } from "pdfjs-dist";
  import type { BinaryMeta, BinarySide } from "$lib/api";
  import type { ModelSide } from "$lib/model/open";
  import { changedRuns, matchPages, type PageMatch, pageLabel, pdfCaption } from "$lib/viewers/pdf";
  import type { Box, PdfPageText } from "$lib/viewers/pdfdoc";
  import { fileUrl } from "$lib/viewers/route";
  import { errorText, VersionPair, versionKey } from "$lib/viewers/sides.svelte";
  import { FLAT_MODES, type FlatMode, swipeDrag } from "$lib/viewers/compare";
  import CompareModes from "./CompareModes.svelte";
  import LfsBinaryCard from "./LfsBinaryCard.svelte";
  import LoadingBar from "./LoadingBar.svelte";
  import SideError from "./SideError.svelte";

  let {
    repoId,
    path,
    before = null,
    after,
    bust = 0,
    meta = null,
    onfetch,
  }: {
    repoId: number;
    path: string;
    before?: ModelSide | null;
    after: ModelSide;
    bust?: number;
    meta?: BinaryMeta | null;
    onfetch?: (side: "before" | "after", meta: BinarySide) => Promise<void>;
  } = $props();

  const SIDES = ["before", "after"] as const;
  type Loaded = { doc: PDFDocumentProxy; pages: PdfPageText[] };

  let progress = $state<{ done: number; total: number }>({ done: 0, total: 0 });
  let pages = $state<PageMatch[]>([]);
  let sel = $state(0);
  let mode = $state<FlatMode>("side");
  let split = $state(0.5);
  let onion = $state(0.5);
  let expanded = $state(false);
  let stage = $state<HTMLDivElement>();
  let canvases = $state<{ before?: HTMLCanvasElement; after?: HTMLCanvasElement }>({});
  let boxes = $state<{ before: Box[]; after: Box[] }>({ before: [], after: [] });
  let width = $state(0);
  let drawSeq = 0;
  /** Pages read per side, for the progress bar. */
  const read = { before: 0, after: 0 };

  async function load(side: ModelSide, key: "before" | "after", signal: AbortSignal): Promise<Loaded> {
    const { openPdf, readPages } = await import("$lib/viewers/pdfdoc");
    const res = await fetch(fileUrl(repoId, path, side.at, bust), { signal });
    if (!res.ok) {
      throw new Error(await res.text());
    }
    const doc = await openPdf(await res.arrayBuffer());
    try {
      if (!signal.aborted) {
        progress = { ...progress, total: progress.total + doc.numPages };
      }
      const count = (n: number) => {
        read[key] = n;
        if (!signal.aborted) {
          progress = { ...progress, done: read.before + read.after };
        }
      };
      return { doc, pages: await readPages(doc, count, () => !signal.aborted) };
    } catch (err) {
      void doc.loadingTask.destroy();
      throw err;
    }
  }

  const pair = new VersionPair<Loaded>(load, (d) => void d.doc.loadingTask.destroy());
  const docs = $derived(pair.after ? { before: pair.before, after: pair.after } : null);
  let drawError = $state<string | null>(null);
  const error = $derived(pair.error ?? drawError);
  const beforeError = $derived(pair.beforeError);

  $effect(() => {
    void versionKey(repoId, path, bust, before, after);
    untrack(() => {
      progress = { done: 0, total: 0 };
      read.before = 0;
      read.after = 0;
      drawError = null;
      pages = [];
      pair.load(before, after);
    });
  });

  // Pages paired up by their text once both versions are read.
  $effect(() => {
    const d = docs;
    if (!d) {
      return;
    }
    const matched: PageMatch[] = d.before
      ? matchPages(
          d.before.pages.map((p) => p.text),
          d.after.pages.map((p) => p.text),
        )
      : d.after.pages.map((_, i) => ({ before: null, after: i, state: "same", noText: false }));
    pages = matched;
    sel = Math.max(0, matched.findIndex((p) => p.state !== "same"));
  });

  onDestroy(() => pair.clear());

  const compare = $derived(!!docs?.before);
  const current = $derived(pages[sel] ?? null);
  const both = $derived(!!current && current.before !== null && current.after !== null);

  $effect(() => {
    if (!stage) {
      return;
    }
    const ro = new ResizeObserver(() => (width = stage?.clientWidth ?? 0));
    ro.observe(stage);
    width = stage.clientWidth;
    return () => ro.disconnect();
  });

  async function draw() {
    const token = ++drawSeq;
    const d = docs;
    const p = current;
    await tick();
    if (!d || !p || width === 0) {
      return;
    }
    const { renderPage } = await import("$lib/viewers/pdfdoc");
    const cols = mode === "side" && both ? 2 : 1;
    const w = Math.max(120, Math.floor((width - 24 - (cols - 1) * 12) / cols));
    const runs = (k: "before" | "after") => {
      const i = p[k];
      const loaded = k === "before" ? d.before : d.after;
      return i === null || !loaded ? [] : loaded.pages[i].runs;
    };
    const mark = (k: "before" | "after") => {
      if (p.state !== "changed" || p.noText) {
        return new Set<number>();
      }
      const other = k === "before" ? "after" : "before";
      return changedRuns(
        runs(k).map((r) => r.str),
        runs(other).map((r) => r.str),
      );
    };
    const next = { before: [] as Box[], after: [] as Box[] };
    for (const k of ["before", "after"] as const) {
      const i = p[k];
      const loaded = k === "before" ? d.before : d.after;
      const canvas = canvases[k];
      if (i === null || !loaded || !canvas) {
        continue;
      }
      const r = await renderPage(loaded.doc, i, canvas, w, runs(k));
      if (!r || token !== drawSeq) {
        return;
      }
      const hit = mark(k);
      next[k] = r.boxes.filter((_, n) => hit.has(n));
    }
    boxes = next;
  }

  $effect(() => {
    void [docs, current, width, mode];
    draw().catch((e) => (drawError = errorText(e)));
  });

  function onkey(e: KeyboardEvent) {
    if ((e.target as HTMLElement).closest("input")) {
      return;
    }
    if (e.key === "ArrowDown" || e.key === "PageDown") {
      e.preventDefault();
      sel = Math.min(pages.length - 1, sel + 1);
    } else if (e.key === "ArrowUp" || e.key === "PageUp") {
      e.preventDefault();
      sel = Math.max(0, sel - 1);
    } else if (e.key === "Escape" && expanded) {
      expanded = false;
    }
  }

  const sideLabel = (k: "before" | "after", p: PageMatch) => {
    const s = k === "before" ? before : after;
    const i = p[k];
    return `${s?.label ?? ""}${i === null ? "" : ` · p.${i + 1}`}`;
  };
</script>

<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
<div class="pdf" class:expanded role="application" aria-label="PDF preview of {path}" tabindex="0" onkeydown={onkey}>
  <div class="bar">
    {#if docs}<span class="pill">PDF · {docs.after.pages.length} pages</span>{/if}
    <CompareModes bind:mode bind:onion enabled={both} modes={FLAT_MODES} onionLabel={before?.label ?? ""} />
    <button type="button" class="tbtn solo" onclick={() => (expanded = !expanded)} aria-pressed={expanded}
      >{expanded ? "Close" : "Expand"}</button
    >
  </div>

  {#if error}
    {#if meta?.after?.lfs && /isn't downloaded/.test(error)}
      <div class="state"><LfsBinaryCard {path} {meta} {onfetch} /></div>
    {:else}
      <p class="state err" role="alert">{error}</p>
    {/if}
  {:else if !docs}
    <p class="state">
      <LoadingBar
        label={progress.total ? `Reading pages… ${progress.done} / ${progress.total}` : "Opening the PDF…"}
        value={progress.total ? progress.done / progress.total : null}
      />
    </p>
  {:else}
    <div class="body">
      <nav class="rail" aria-label="Pages">
        {#each pages as p, i (i)}
          <button
            type="button"
            class="page {p.state}"
            class:scan={p.noText}
            class:on={i === sel}
            aria-current={i === sel ? "page" : undefined}
            title={p.noText ? "No text on this page: paired by position" : p.state}
            onclick={() => (sel = i)}>{pageLabel(p)}</button
          >
        {/each}
      </nav>
      <div class="stage" bind:this={stage}>
        {#if current}
          <div class="pages {both ? mode : 'side'}" style:--split={split} style:--onion={onion}>
            {#each SIDES as k (k)}
              {#if k === "before" && beforeError && before}
                <div class="sheet failed"><SideError label={before.label} error={beforeError} meta={meta?.before} {onfetch} /></div>
              {:else if current[k] !== null}
                <div class="sheet {k}">
                  <span class="lbl">{sideLabel(k, current)}</span>
                  <canvas bind:this={canvases[k]} aria-label="{sideLabel(k, current)}"></canvas>
                  {#each boxes[k] as b, n (n)}
                    <span class="hl" style:left="{b.x}px" style:top="{b.y}px" style:width="{b.w}px" style:height="{b.h}px"></span>
                  {/each}
                </div>
              {/if}
            {/each}
            {#if both && mode === "swipe"}
              <div class="swipe" style:left="{split * 100}%">
                <button type="button" class="handle" aria-label="Drag to swipe" use:swipeDrag={{ set: (v) => (split = v) }}>⇔</button>
              </div>
            {/if}
          </div>
        {/if}
      </div>
    </div>
    <div class="cap">
      {#each pdfCaption(pages, docs.after.pages.length, compare) as t, i (i)}
        {#if i > 0}<span>·</span>{/if}
        {#if i === 0}<b>{t}</b>{:else}<span>{t}</span>{/if}
      {/each}
    </div>
  {/if}
</div>

<style>
  .pdf {
    display: grid;
    grid-template-rows: auto minmax(0, 1fr) auto;
    min-height: 420px;
    height: 100%;
    outline: none;
    background: var(--panel);
  }
  .pdf.expanded {
    position: fixed;
    inset: 0;
    z-index: 50;
  }
  .bar {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 6px 10px;
    border-bottom: 1px solid var(--line);
  }
  .bar .solo {
    margin-left: auto;
  }
  .pill {
    font: 10.5px var(--mono);
    padding: 1px 7px;
    border-radius: 999px;
    background: var(--hover);
    color: var(--muted);
  }
  .state {
    margin: 12px 10px;
    font-size: 11.5px;
  }
  .err {
    color: var(--bad-ink);
  }
  .body {
    display: grid;
    grid-template-columns: 46px minmax(0, 1fr);
    min-height: 0;
  }
  .rail {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 8px 6px;
    overflow-y: auto;
    border-right: 1px solid var(--line);
  }
  .page {
    all: unset;
    flex: none;
    height: 40px;
    display: grid;
    place-items: end center;
    padding-bottom: 2px;
    border-radius: 3px;
    border: 1px solid var(--line);
    background: var(--bg);
    font: 9.5px var(--mono);
    color: var(--muted);
    cursor: default;
  }
  .page.changed {
    border: 2px solid var(--warn-ink);
  }
  .page.added {
    border: 2px solid var(--add-ink);
    background: var(--add);
  }
  .page.removed {
    border: 2px solid var(--bad-ink);
    background: var(--del);
    text-decoration: line-through;
  }
  .page.scan {
    border-style: dashed;
  }
  .page.on {
    outline: 2px solid var(--l0);
    outline-offset: 1px;
    color: var(--fg);
  }
  .stage {
    overflow: auto;
    min-height: 0;
    padding: 12px;
    background: var(--bg);
  }
  .pages {
    position: relative;
    display: flex;
    gap: 12px;
    align-items: flex-start;
  }
  .pages.swipe,
  .pages.onion {
    display: grid;
  }
  .pages.swipe > .sheet,
  .pages.onion > .sheet {
    grid-area: 1 / 1;
  }
  .pages.swipe > .sheet.after {
    clip-path: inset(0 0 0 calc(var(--split) * 100%));
  }
  .pages.onion > .sheet.before {
    z-index: 1;
    opacity: var(--onion);
  }
  .sheet {
    position: relative;
    box-shadow: 0 1px 4px rgb(0 0 0 / 0.18);
    background: #fff;
  }
  .sheet.failed {
    align-self: start;
    max-width: 260px;
    background: var(--panel);
  }
  canvas {
    display: block;
  }
  .lbl {
    position: absolute;
    top: -2px;
    left: 0;
    transform: translateY(-100%);
    font: 10px var(--mono);
    color: var(--muted);
    white-space: nowrap;
  }
  .pages.swipe .lbl,
  .pages.onion .lbl {
    display: none;
  }
  .hl {
    position: absolute;
    background: rgb(255 176 32 / 0.35);
    outline: 1px solid rgb(214 140 0 / 0.7);
    pointer-events: none;
  }
  .swipe {
    position: absolute;
    top: 0;
    bottom: 0;
    width: 0;
    z-index: 2;
  }
  .swipe::before {
    content: "";
    position: absolute;
    inset: 0 auto 0 -1px;
    width: 2px;
    background: var(--l0);
  }
  .handle {
    all: unset;
    position: absolute;
    top: 40px;
    left: -14px;
    width: 28px;
    height: 28px;
    border-radius: 50%;
    background: #fff;
    color: #333;
    display: grid;
    place-items: center;
    font: 700 12px var(--mono);
    cursor: ew-resize;
    box-shadow: 0 1px 4px rgb(0 0 0 / 0.35);
    touch-action: none;
  }
  .seg {
    display: inline-flex;
    border: 1px solid var(--line);
    border-radius: 5px;
    overflow: hidden;
  }
  .tbtn {
    all: unset;
    font-size: 10.5px;
    padding: 1px 7px;
    color: var(--muted);
    border-right: 1px solid var(--line);
    cursor: default;
    white-space: nowrap;
  }
  .tbtn:last-child {
    border-right: 0;
  }
  .tbtn.solo {
    border: 1px solid var(--line);
    border-radius: 5px;
  }
  .tbtn:hover:not(:disabled) {
    background: var(--hover);
    color: var(--fg);
  }
  .tbtn.on {
    background: var(--sel);
    color: var(--fg);
    font-weight: 600;
  }
  .tbtn:disabled {
    opacity: 0.4;
  }
  .tbtn:focus-visible,
  .page:focus-visible {
    outline: 2px solid var(--l0);
  }
  .cap {
    display: flex;
    flex-wrap: wrap;
    gap: 5px;
    padding: 5px 10px;
    border-top: 1px solid var(--line);
    font-size: 11px;
    color: var(--muted);
  }
</style>
