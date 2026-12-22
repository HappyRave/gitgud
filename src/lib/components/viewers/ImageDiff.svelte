<script lang="ts" module>
  export interface ImageSide {
    label: string;
    url: string;
  }

  let nextFilterUid = 0;
</script>

<script lang="ts">
  import { onDestroy, untrack } from "svelte";
  import { LFS_AUTO_FETCH_MAX_BYTES, type BinarySide } from "$lib/api";
  import { overlay, type Size } from "$lib/viewers/compare";
  import type { Channel } from "$lib/viewers/heatmap";
  import { HeatmapWorker } from "$lib/viewers/heatmapWorker";
  import { formatSizeDelta, imageFormatLabel } from "$lib/images";
  import { formatBytes } from "$lib/text";
  import { SideFetches } from "$lib/lfsFetch.svelte";
  import ContextMenu, { grouped } from "$lib/components/chrome/ContextMenu.svelte";
  import Icon from "$lib/components/chrome/Icon.svelte";
  import SwipeDivider from "$lib/components/chrome/SwipeDivider.svelte";
  import ViewerFrame from "./ViewerFrame.svelte";

  let {
    before,
    after,
    path = "",
    beforeMeta = null,
    afterMeta = null,
    onfetch,
  }: {
    before: ImageSide;
    after: ImageSide;
    path?: string;
    beforeMeta?: BinarySide | null;
    afterMeta?: BinarySide | null;
    onfetch?: (side: "before" | "after", meta: BinarySide) => Promise<void>;
  } = $props();

  const filterUid = `imgch-${++nextFilterUid}`;

  type Mode = "side" | "swipe" | "onion" | "diff";
  type Backdrop = "checker" | "dark" | "light";

  const ZOOM_STEPS = [0.25, 0.5, 1, 2, 4, 8, 16];
  const CHANNELS: Record<Channel, string> = { rgba: "RGBA", rgb: "RGB", r: "Red", g: "Green", b: "Blue", a: "Alpha" };
  const BACKDROPS: Record<Backdrop, string> = { checker: "Checker", dark: "Dark", light: "Light" };

  let expanded = $state(false);
  let menu = $state<{ which: "channel" | "backdrop"; x: number; y: number } | null>(null);

  let chosenMode = $state<Mode>("side");
  let channel = $state<Channel>("rgba");
  let backdrop = $state<Backdrop>("checker");
  let pixelated = $state(false);
  let zoom = $state<number | "fit">("fit");
  let pan = $state({ x: 0, y: 0 });
  /** Swipe position or onion opacity of the "after" image, 0–100. */
  let mix = $state(50);
  let diffGain = $state<1 | 4 | 16>(4);
  /** Per URL: its pixel size once loaded, or why it didn't load. */
  let loaded = $state<Record<string, { w: number; h: number } | { error: string }>>({});
  let loadedImgs = $state<Record<string, HTMLImageElement>>({});
  const fetches = new SideFetches();
  let diffCanvas = $state<HTMLCanvasElement | null>(null);
  let diffStats = $state<{ changedPct: string; maxDelta: number; sizeDiff: string | null } | null>(null);
  let diffError = $state<string | null>(null);
  /** The heatmap's worker while Diff shows, with the image pair it holds; plain, so it tracks nothing. */
  let heat: { worker: HeatmapWorker; b: HTMLImageElement; a: HTMLImageElement; w: number; h: number } | null = null;
  let pairEl = $state<HTMLDivElement | null>(null);
  let lastPath = "";
  let loadSeq = 0;
  let stopDrag: (() => void) | null = null;

  function endDrag() {
    stopDrag?.();
    stopDrag = null;
  }

  function stopHeatmap() {
    heat?.worker.stop();
    heat = null;
  }

  onDestroy(() => {
    endDrag();
    stopHeatmap();
  });

  $effect(() => {
    const curPath = path;
    void before.url;
    void after.url;
    loadSeq++;
    const shown = [before.url, after.url];
    untrack(() => {
      // An image whose URL didn't change won't fire load again.
      loaded = Object.fromEntries(Object.entries(loaded).filter(([url]) => shown.includes(url)));
      loadedImgs = Object.fromEntries(Object.entries(loadedImgs).filter(([url]) => shown.includes(url)));
      if (curPath !== lastPath) {
        lastPath = curPath;
        zoom = "fit";
        pan = { x: 0, y: 0 };
      }
      stopHeatmap();
      fetches.reset();
    });
    diffStats = null;
    diffError = null;
  });

  function onLoad(url: string, event: Event) {
    const img = event.currentTarget as HTMLImageElement;
    loaded[url] = { w: img.naturalWidth, h: img.naturalHeight };
    loadedImgs[url] = img;
  }

  /** The protocol answers failures with a plain-text reason; show it. */
  async function onError(url: string) {
    const seq = loadSeq;
    loaded[url] = { error: "not in this version" };
    try {
      const response = await fetch(url);
      if (seq === loadSeq && !response.ok) {
        loaded[url] = { error: await response.text() };
      }
    } catch (err) {
      if (seq === loadSeq) {
        console.error(`image ${url}:`, err);
      }
    }
  }

  function sizeOf(url: string): Size | null {
    const l = loaded[url];
    return l && !("error" in l) ? l : null;
  }

  const overlaid = $derived.by(() => {
    const b = sizeOf(before.url);
    const a = sizeOf(after.url);
    return b && a ? overlay(b, a) : null;
  });
  const both = $derived(overlaid !== null);

  /** What shows: there is nothing to compare until both versions are in. */
  const mode = $derived<Mode>(both ? chosenMode : "side");

  const formatLabel = $derived(path ? imageFormatLabel(path) : null);
  const deltaLabel = $derived(formatSizeDelta(beforeMeta?.size, afterMeta?.size));
  const facts = $derived([...(formatLabel ? [{ text: formatLabel }] : []), ...(deltaLabel ? [{ text: deltaLabel, changed: true }] : [])]);

  function isGated(meta: BinarySide | null | undefined): meta is BinarySide {
    return Boolean(meta?.lfs && meta.hydrated === false && meta.size > LFS_AUTO_FETCH_MAX_BYTES);
  }

  function info(url: string, meta?: BinarySide | null) {
    if (isGated(meta)) {
      return `not downloaded (${formatBytes(meta.size)})`;
    }
    const l = loaded[url];
    return !l ? "loading…" : "error" in l ? l.error : `${l.w} × ${l.h}`;
  }

  const channelItems = $derived(
    grouped(
      (["rgba", "rgb"] as const).map((c) => ({ label: CHANNELS[c], checked: channel === c, run: () => (channel = c) })),
      (["r", "g", "b", "a"] as const).map((c) => ({ label: CHANNELS[c], checked: channel === c, run: () => (channel = c) })),
    ),
  );
  const backdropItems = $derived(
    grouped(
      (["checker", "dark", "light"] as const).map((b) => ({ label: BACKDROPS[b], checked: backdrop === b, run: () => (backdrop = b) })),
      [{ label: "Sharp pixels", checked: pixelated, run: () => (pixelated = !pixelated) }],
    ),
  );

  const filterCss = $derived(channel === "rgba" ? undefined : `url(#${filterUid}-${channel})`);

  const zoomLabel = $derived(zoom === "fit" ? "Fit" : `${Math.round(zoom * 100)}%`);

  const transformStyle = $derived(zoom === "fit" ? "" : `transform: translate(${pan.x}px, ${pan.y}px) scale(${zoom})`);
  const sideImgStyle = $derived([transformStyle, filterCss ? `filter: ${filterCss}` : ""].filter(Boolean).join("; "));

  function stepZoom(dir: -1 | 1) {
    const current = zoom === "fit" ? 1 : zoom;
    if (dir > 0) {
      const next = ZOOM_STEPS.find((z) => z > current + 0.001) ?? ZOOM_STEPS[ZOOM_STEPS.length - 1];
      zoom = next;
    } else {
      const rev = [...ZOOM_STEPS].reverse();
      const next = rev.find((z) => z < current - 0.001) ?? ZOOM_STEPS[0];
      zoom = next;
    }
  }

  function toggleFitZoom() {
    pan = { x: 0, y: 0 };
    zoom = zoom === "fit" ? 1 : "fit";
  }

  function resetView() {
    zoom = "fit";
    pan = { x: 0, y: 0 };
  }

  function onWheel(event: WheelEvent) {
    if (!event.ctrlKey && zoom === "fit") {
      return;
    }
    event.preventDefault();
    stepZoom(event.deltaY < 0 ? 1 : -1);
  }

  function onViewportPointerDown(event: PointerEvent) {
    if (event.button !== 0) {
      return;
    }
    if (mode === "swipe" && zoom === "fit") {
      endDrag();
      const box = pairEl ?? (event.currentTarget as HTMLElement);
      const updateMix = (clientX: number) => {
        const rect = box.getBoundingClientRect();
        if (rect.width <= 0) return;
        const pct = Math.max(0, Math.min(100, ((clientX - rect.left) / rect.width) * 100));
        mix = Math.round(pct);
      };
      updateMix(event.clientX);
      const onMove = (e: PointerEvent) => updateMix(e.clientX);
      const onUp = () => endDrag();
      window.addEventListener("pointermove", onMove);
      window.addEventListener("pointerup", onUp);
      window.addEventListener("pointercancel", onUp);
      stopDrag = () => {
        window.removeEventListener("pointermove", onMove);
        window.removeEventListener("pointerup", onUp);
        window.removeEventListener("pointercancel", onUp);
      };
      return;
    }
    if (zoom === "fit") {
      return;
    }
    event.preventDefault();
    endDrag();
    const startX = event.clientX - pan.x;
    const startY = event.clientY - pan.y;
    const onMove = (e: PointerEvent) => {
      pan = { x: e.clientX - startX, y: e.clientY - startY };
    };
    const onUp = () => endDrag();
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
    window.addEventListener("pointercancel", onUp);
    stopDrag = () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("pointercancel", onUp);
    };
  }

  function runFetch(which: "before" | "after", meta: BinarySide) {
    const fetch = onfetch;
    if (fetch) {
      fetches.run(which, () => fetch(which, meta));
    }
  }

  // Off Diff mode the worker and its pixels go.
  $effect(() => {
    if (mode !== "diff") {
      untrack(stopHeatmap);
    }
  });

  $effect(() => {
    if (mode !== "diff" || !both || !diffCanvas) {
      return;
    }
    const canvas = diffCanvas;
    const bImg = loadedImgs[before.url];
    const aImg = loadedImgs[after.url];
    const bInfo = loaded[before.url];
    const aInfo = loaded[after.url];
    if (!bImg || !aImg || !bInfo || !aInfo || "error" in bInfo || "error" in aInfo) {
      return;
    }
    const w = Math.max(bInfo.w, aInfo.w, 1);
    const h = Math.max(bInfo.h, aInfo.h, 1);
    const ch = channel;
    const gain = diffGain;
    // Channel and gain only paint again; the pixels are read once per image pair.
    if (heat?.worker.dead) {
      untrack(stopHeatmap);
    }
    if (!heat || heat.b !== bImg || heat.a !== aImg || heat.w !== w || heat.h !== h) {
      heat ??= { worker: new HeatmapWorker(), b: bImg, a: aImg, w, h };
      Object.assign(heat, { b: bImg, a: aImg, w, h });
      heat.worker.setPair(bImg, aImg, w, h);
    }
    heat.worker.paint(ch, gain).then(
      (map) => {
        if (!map) {
          return;
        }
        canvas.width = w;
        canvas.height = h;
        const ctx = canvas.getContext("bitmaprenderer");
        if (!ctx) {
          map.bitmap.close();
          diffError = "Pixel diff unavailable in this environment.";
          return;
        }
        ctx.transferFromImageBitmap(map.bitmap);
        diffError = null;
        diffStats = {
          changedPct: ((map.changed / (w * h)) * 100).toFixed(2),
          maxDelta: map.maxDelta,
          sizeDiff: bInfo.w !== aInfo.w || bInfo.h !== aInfo.h ? `${bInfo.w}×${bInfo.h} → ${aInfo.w}×${aInfo.h}` : null,
        };
      },
      (err) => {
        diffError = err instanceof Error ? err.message : String(err);
        diffStats = null;
      },
    );
  });
</script>

<svg class="filters" aria-hidden="true" width="0" height="0">
  <defs>
    <filter id="{filterUid}-rgb" color-interpolation-filters="sRGB">
      <feColorMatrix type="matrix" values="1 0 0 0 0  0 1 0 0 0  0 0 1 0 0  0 0 0 0 1" />
    </filter>
    <filter id="{filterUid}-r" color-interpolation-filters="sRGB">
      <feColorMatrix type="matrix" values="1 0 0 0 0  1 0 0 0 0  1 0 0 0 0  0 0 0 0 1" />
    </filter>
    <filter id="{filterUid}-g" color-interpolation-filters="sRGB">
      <feColorMatrix type="matrix" values="0 1 0 0 0  0 1 0 0 0  0 1 0 0 0  0 0 0 0 1" />
    </filter>
    <filter id="{filterUid}-b" color-interpolation-filters="sRGB">
      <feColorMatrix type="matrix" values="0 0 1 0 0  0 0 1 0 0  0 0 1 0 0  0 0 0 0 1" />
    </filter>
    <filter id="{filterUid}-a" color-interpolation-filters="sRGB">
      <feColorMatrix type="matrix" values="0 0 0 1 0  0 0 0 1 0  0 0 0 1 0  0 0 0 0 1" />
    </filter>
  </defs>
</svg>

{#snippet pillMenu(which: "channel" | "backdrop", name: string, label: string)}
  <button
    type="button"
    class="tbtn solo"
    aria-label="{name}: {label}"
    title={name}
    aria-haspopup="menu"
    onclick={(e) => {
      const box = e.currentTarget.getBoundingClientRect();
      menu = { which, x: box.right, y: box.bottom + 4 };
    }}><span>{label}</span> <Icon name="caret" /></button
  >
{/snippet}

<ViewerFrame kind="image" rows="minmax(0, 1fr)" {facts} bind:expanded>
  {#snippet bar()}
    <div class="seg" role="radiogroup" aria-label="Compare">
      {#each [["side", "Side by side"], ["swipe", "Swipe"], ["onion", "Onion"], ["diff", "Diff"]] as [m, label] (m)}
        <button
          type="button"
          class="tbtn"
          class:on={mode === m}
          role="radio"
          aria-checked={mode === m}
          disabled={m !== "side" && !both}
          onclick={() => (chosenMode = m as Mode)}>{label}</button
        >
      {/each}
    </div>
    <div class="seg" role="group" aria-label="Zoom">
      <button type="button" class="tbtn" aria-label="Zoom out" onclick={() => stepZoom(-1)}><Icon name="remove" /></button>
      <button type="button" class="tbtn" aria-label="Toggle fit zoom" onclick={toggleFitZoom}>{zoomLabel}</button>
      <button type="button" class="tbtn" aria-label="Zoom in" onclick={() => stepZoom(1)}><Icon name="add" /></button>
    </div>
    {@render pillMenu("channel", "Channels", CHANNELS[channel])}
    {@render pillMenu("backdrop", "Backdrop", BACKDROPS[backdrop])}
  {/snippet}

  <div class="box" class:full={expanded}>
    <section class="imgdiff" aria-label="Image diff">
      {#if mode === "side"}
        <div class="side">
          {#each [{ which: "before" as const, side: before, meta: beforeMeta }, { which: "after" as const, side: after, meta: afterMeta }] as item (item.which)}
            {@const loadState = loaded[item.side.url]}
            {@const gated = isGated(item.meta)}
            <figure>
              <figcaption>
                <span>{item.side.label}</span>
                {#if item.meta?.lfs}
                  <span class="badge lfs">LFS</span>
                  <span class="pill" class:ok={item.meta.hydrated !== false} class:ptr={item.meta.hydrated === false}>
                    {item.meta.hydrated === false ? "Not downloaded" : "Downloaded"}
                  </span>
                {/if}
              </figcaption>
              <!-- svelte-ignore a11y_no_static_element_interactions -->
              <div
                class="frame bg-{backdrop}"
                class:zoomed={zoom !== "fit"}
                onwheel={onWheel}
                onpointerdown={onViewportPointerDown}
                ondblclick={resetView}
              >
                {#if gated && item.meta}
                  <div class="gate">
                    <span>LFS object not downloaded ({formatBytes(item.meta.size)})</span>
                    {#if onfetch}
                      <button
                        type="button"
                        class="fetchbtn"
                        disabled={fetches.running[item.which]}
                        onclick={() => item.meta && runFetch(item.which, item.meta)}
                      >
                        {fetches.running[item.which] ? "Fetching…" : `Fetch LFS object (${formatBytes(item.meta.size)})`}
                      </button>
                    {/if}
                    {#if fetches.error[item.which]}
                      <span class="ferr" role="alert">{fetches.error[item.which]}</span>
                    {/if}
                  </div>
                {:else if !(loadState && "error" in loadState)}
                  <img
                    src={item.side.url}
                    alt={item.side.label}
                    crossorigin="anonymous"
                    class:pixelated
                    style={sideImgStyle}
                    onload={(e) => onLoad(item.side.url, e)}
                    onerror={() => onError(item.side.url)}
                  />
                {:else if item.meta?.lfs && onfetch}
                  <div class="gate">
                    <span>{loadState.error}</span>
                    <button
                      type="button"
                      class="fetchbtn"
                      disabled={fetches.running[item.which]}
                      onclick={() => item.meta && runFetch(item.which, item.meta)}
                    >
                      {fetches.running[item.which] ? "Fetching…" : "Fetch LFS object"}
                    </button>
                    {#if fetches.error[item.which]}
                      <span class="ferr" role="alert">{fetches.error[item.which]}</span>
                    {/if}
                  </div>
                {/if}
              </div>
              <span class="meta ab">
                <span>{info(item.side.url, item.meta)}</span>
                {#if item.meta}
                  <span>· {formatBytes(item.meta.size)}</span>
                {/if}
                {#if item.meta?.oid}
                  <span class="mono" title="sha256:{item.meta.oid}">· {item.meta.oid.slice(0, 8)}</span>
                {/if}
              </span>
            </figure>
          {/each}
        </div>
      {:else if mode === "diff"}
        <div class="diffbar">
          <div class="seg" role="radiogroup" aria-label="Diff gain">
            {#each [1, 4, 16] as g (g)}
              <button
                type="button"
                class="tbtn"
                class:on={diffGain === g}
                role="radio"
                aria-checked={diffGain === g}
                onclick={() => (diffGain = g as 1 | 4 | 16)}>{g}×</button
              >
            {/each}
          </div>
          {#if diffStats}
            <span class="ab">{diffStats.changedPct}% changed · max Δ {diffStats.maxDelta}/255</span>
            {#if diffStats.sizeDiff}
              <span class="pill ptr">Dimensions differ: {diffStats.sizeDiff}</span>
            {/if}
          {/if}
        </div>
        <!-- svelte-ignore a11y_no_static_element_interactions -->
        <div
          class="stack bg-{backdrop}"
          class:zoomed={zoom !== "fit"}
          onwheel={onWheel}
          onpointerdown={onViewportPointerDown}
          ondblclick={resetView}
        >
          {#if diffError}
            <p class="ab errpad" role="status">{diffError}</p>
          {:else}
            <!-- The heatmap is already per channel: the channel filter on top would whiten or grey it. -->
            <canvas bind:this={diffCanvas} class:pixelated style={transformStyle} aria-label="Pixel difference heatmap"></canvas>
          {/if}
        </div>
      {:else if overlaid}
        <!-- svelte-ignore a11y_no_static_element_interactions -->
        <div
          class="stack bg-{backdrop}"
          class:zoomed={zoom !== "fit"}
          class:swipable={mode === "swipe" && zoom === "fit"}
          onwheel={onWheel}
          onpointerdown={onViewportPointerDown}
          ondblclick={resetView}
        >
          <div class="pair" bind:this={pairEl} style={transformStyle} style:--w={overlaid.w} style:--h={overlaid.h}>
            {#each [{ side: before, share: overlaid.before, top: false }, { side: after, share: overlaid.after, top: true }] as { side, share, top } (top)}
              <img
                class:top
                class:swipe={mode === "swipe"}
                class:pixelated
                src={side.url}
                alt={side.label}
                crossorigin="anonymous"
                style:width="{share.w * 100}%"
                style:height="{share.h * 100}%"
                style:--cut="{mix / share.w}%"
                style:opacity={top && mode === "onion" ? mix / 100 : 1}
                style:filter={filterCss}
              />
            {/each}
            {#if mode === "swipe"}<SwipeDivider value={mix / 100} interactive={false} lineClass="static" />{/if}
          </div>
        </div>
        <label class="slider">
          <span class="ab">{before.label}</span>
          <input
            type="range"
            min="0"
            max="100"
            bind:value={mix}
            aria-label={mode === "swipe" ? "Swipe position" : "Opacity of the new image"}
          />
          <span class="ab">{after.label}</span>
        </label>
      {/if}
    </section>
  </div>
</ViewerFrame>

{#if menu}
  <ContextMenu x={menu.x} y={menu.y} right items={menu.which === "channel" ? channelItems : backdropItems} onclose={() => (menu = null)} />
{/if}

<style>
  .filters {
    position: absolute;
    width: 0;
    height: 0;
    pointer-events: none;
  }
  .box {
    --img-h: 320px;
    position: relative;
    display: grid;
    min-height: 0;
  }
  .box.full {
    --img-h: calc(100vh - 150px);
  }
  .imgdiff {
    display: grid;
    align-content: start;
    gap: 8px;
    min-height: 0;
    overflow: auto;
    padding: 8px 10px;
    font: 12px/18px var(--body);
  }
  .diffbar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
  }
  .badge {
    font: 700 10px var(--mono);
    padding: 1px 5px;
    border-radius: 3px;
    background: var(--hover);
    color: var(--fg);
  }
  .side {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    align-items: start;
    gap: 10px;
  }
  figure {
    margin: 0;
    display: grid;
    gap: 4px;
    min-width: 0;
  }
  figcaption {
    display: flex;
    align-items: center;
    gap: 5px;
    flex-wrap: wrap;
    font: 600 11.5px var(--body);
  }
  .frame,
  .stack {
    display: grid;
    place-items: center;
    min-height: 100px;
    border: 1px solid var(--line);
    border-radius: 4px;
    overflow: hidden;
  }
  .bg-checker {
    background: repeating-conic-gradient(var(--hover) 0 25%, var(--panel) 0 50%) 0 0 / 14px 14px;
  }
  .bg-dark {
    background: #11151c;
  }
  .bg-light {
    background: #f4f6f9;
  }
  .frame.zoomed,
  .stack.zoomed {
    height: var(--img-h);
    cursor: grab;
  }
  .frame.zoomed:active,
  .stack.zoomed:active {
    cursor: grabbing;
  }
  .stack.swipable {
    cursor: ew-resize;
  }
  img,
  canvas {
    max-width: 100%;
    max-height: var(--img-h);
    image-rendering: auto;
    user-select: none;
    -webkit-user-drag: none;
  }
  .zoomed img,
  .zoomed canvas,
  .zoomed .pair {
    max-width: none;
    max-height: none;
    transform-origin: center center;
  }
  img.pixelated,
  canvas.pixelated {
    image-rendering: pixelated;
  }
  .gate {
    display: grid;
    gap: 6px;
    justify-items: center;
    padding: 14px 10px;
    text-align: center;
    color: var(--muted);
    font-size: 11.5px;
  }
  .ferr {
    color: var(--bad-ink);
    font-size: 11px;
  }
  .meta {
    display: flex;
    flex-wrap: wrap;
    gap: 5px;
  }
  .stack {
    position: relative;
  }
  .pair {
    position: relative;
    width: min(var(--w) * 1px, 100%, var(--img-h) * var(--w) / var(--h));
    aspect-ratio: var(--w) / var(--h);
  }
  .zoomed .pair {
    width: calc(var(--w) * 1px);
  }
  .pair img {
    position: absolute;
    top: 0;
    left: 0;
    max-width: none;
    max-height: none;
  }
  .pair .swipe {
    clip-path: inset(0 calc(100% - var(--cut)) 0 0);
  }
  .pair .top.swipe {
    clip-path: inset(0 0 0 var(--cut));
  }
  .pair :global(.swipe-line.static)::before {
    width: 2px;
    background: var(--l0);
    box-shadow: none;
  }
  .slider {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .slider input {
    flex: 1;
  }
  .errpad {
    padding: 16px;
  }
</style>
