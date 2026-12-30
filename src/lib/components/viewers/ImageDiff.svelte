<script lang="ts" module>
  export interface ImageSide {
    label: string;
    url: string;
  }

  let nextFilterUid = 0;
</script>

<script lang="ts">
  import { onDestroy, type Snippet, untrack } from "svelte";
  import { LFS_AUTO_FETCH_MAX_BYTES, type BinarySide } from "$lib/api";
  import { FLAT_MODES, type FlatMode, overlay, type Size } from "$lib/viewers/compare";
  import type { Channel } from "$lib/viewers/heatmap";
  import { HeatmapWorker } from "$lib/viewers/heatmapWorker";
  import { formatSizeDelta, imageFormatLabel } from "$lib/images";
  import { formatBytes } from "$lib/text";
  import { type FetchLfs, SideFetches } from "$lib/lfs/fetch.svelte";
  import { grouped } from "$lib/menu";
  import ContextMenu from "$lib/components/chrome/ContextMenu.svelte";
  import Icon from "$lib/components/chrome/Icon.svelte";
  import Seg from "$lib/components/chrome/Seg.svelte";
  import FetchLfsButton from "$lib/components/lfs/FetchLfsButton.svelte";
  import SwipeDivider from "$lib/components/chrome/SwipeDivider.svelte";
  import ViewerFrame from "./ViewerFrame.svelte";

  let {
    before,
    after,
    path = "",
    beforeMeta = null,
    afterMeta = null,
    onfetch,
    action,
  }: {
    before: ImageSide;
    after: ImageSide;
    path?: string;
    beforeMeta?: BinarySide | null;
    afterMeta?: BinarySide | null;
    onfetch?: FetchLfs;
    /** What can be done with a side, at the end of its caption in every mode. */
    action?: Snippet<["before" | "after"]>;
  } = $props();

  const filterUid = `imgch-${++nextFilterUid}`;

  type Mode = FlatMode | "diff";
  type Backdrop = "checker" | "dark" | "light";

  const MODES: [Mode, string][] = [...FLAT_MODES, ["diff", "Diff"]];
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
  let dragging: AbortController | null = null;

  const endDrag = () => dragging?.abort();

  /** Follows the pointer, wherever it goes, until it is let go. */
  function drag(onmove: (e: PointerEvent) => void) {
    endDrag();
    dragging = new AbortController();
    const { signal } = dragging;
    window.addEventListener("pointermove", onmove, { signal });
    window.addEventListener("pointerup", endDrag, { signal });
    window.addEventListener("pointercancel", endDrag, { signal });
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
    if (zoom !== "fit") {
      event.preventDefault();
      const startX = event.clientX - pan.x;
      const startY = event.clientY - pan.y;
      drag((e) => (pan = { x: e.clientX - startX, y: e.clientY - startY }));
    } else if (mode === "swipe") {
      const box = pairEl ?? (event.currentTarget as HTMLElement);
      const swipe = (e: PointerEvent) => {
        const { left, width } = box.getBoundingClientRect();
        if (width > 0) {
          mix = Math.round(Math.max(0, Math.min(100, ((e.clientX - left) / width) * 100)));
        }
      };
      swipe(event);
      drag(swipe);
    }
  }

  // Off Diff mode the worker and its pixels go, and a failure: coming back tries again.
  $effect(() => {
    if (mode !== "diff") {
      diffError = null;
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
      diffError = null;
      const fresh = { worker: heat?.worker ?? new HeatmapWorker(), b: bImg, a: aImg, w, h };
      heat = fresh;
      void fresh.worker.setPair(bImg, aImg, w, h)?.catch((err) => failed(fresh, err));
    }
    const asked = heat;
    asked.worker.paint(ch, gain).then(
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
      (err) => failed(asked, err),
    );
  });

  /** Says why the pair `asked` can't be compared, unless another replaced it. */
  function failed(asked: typeof heat, err: unknown) {
    if (heat === asked) {
      diffError = err instanceof Error ? err.message : String(err);
      diffStats = null;
    }
  }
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
    <Seg
      label="Compare"
      options={MODES.map(([value, label]) => ({ value, label, disabled: value !== "side" && !both }))}
      value={mode}
      onpick={(m) => (chosenMode = m)}
    />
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
      {#if action && mode !== "side"}
        <div class="side">
          <span class="caption"><span>{before.label}</span><span class="act">{@render action("before")}</span></span>
          <span class="caption"><span>{after.label}</span><span class="act">{@render action("after")}</span></span>
        </div>
      {/if}
      {#if mode === "side"}
        <div class="side">
          {#each [{ which: "before" as const, side: before, meta: beforeMeta }, { which: "after" as const, side: after, meta: afterMeta }] as item (item.which)}
            {@const loadState = loaded[item.side.url]}
            {@const gated = isGated(item.meta)}
            <figure>
              <figcaption class="caption">
                <span>{item.side.label}</span>
                {#if item.meta?.lfs}
                  <span class="badge lfs">LFS</span>
                  <span class="pill" class:ok={item.meta.hydrated !== false} class:ptr={item.meta.hydrated === false}>
                    {item.meta.hydrated === false ? "Not downloaded" : "Downloaded"}
                  </span>
                {/if}
                {#if action}<span class="act">{@render action(item.which)}</span>{/if}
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
                      <FetchLfsButton {fetches} side={item.which} size={item.meta.size} fetch={() => onfetch(item.which, item.meta)} />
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
                    <FetchLfsButton {fetches} side={item.which} fetch={() => onfetch(item.which, item.meta)} />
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
          <Seg
            label="Diff gain"
            options={([1, 4, 16] as const).map((value) => ({ value, label: `${value}×` }))}
            value={diffGain}
            onpick={(g) => (diffGain = g)}
          />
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
          <div class="pair sheets" class:swipe={mode === "swipe"} bind:this={pairEl} style={transformStyle} style:--w={overlaid.w} style:--h={overlaid.h}>
            {#each [{ which: "before", side: before, share: overlaid.before }, { which: "after", side: after, share: overlaid.after }] as { which, side, share } (which)}
              <img
                class="sheet {which}"
                class:pixelated
                src={side.url}
                alt={side.label}
                crossorigin="anonymous"
                style:width="{share.w * 100}%"
                style:height="{share.h * 100}%"
                style:--cut="{mix / share.w}%"
                style:opacity={which === "after" && mode === "onion" ? mix / 100 : 1}
                style:filter={filterCss}
              />
            {/each}
            {#if mode === "swipe"}<SwipeDivider value={mix / 100} />{/if}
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
  .caption {
    display: flex;
    align-items: center;
    gap: 5px;
    flex-wrap: wrap;
    font: 600 11.5px var(--body);
  }
  .act {
    margin-left: auto;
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
