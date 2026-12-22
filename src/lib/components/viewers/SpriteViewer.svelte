<script lang="ts">
  import { onDestroy, untrack } from "svelte";
  import { type BinaryMeta, type BinarySide, type Sprite, type SpriteSheet, spriteSheet } from "$lib/api";
  import { type Failure, failure, refusal } from "$lib/failure";
  import { imageUrl } from "$lib/images";
  import type { ModelSide } from "$lib/model/open";
  import { toVersion } from "$lib/model/source";
  import { VersionLoad, versionKey } from "$lib/viewers/sides.svelte";
  import { setViewerChoice, viewerChoice } from "$lib/prefs.svelte";
  import { FLAT_MODES, type FlatMode, overlay } from "$lib/viewers/compare";
  import { SPRITE_LAYERS, type SpriteLayer, spriteBox, spriteCaption, spriteStates } from "$lib/viewers/sprites";
  import CompareModes from "$lib/components/compare/CompareModes.svelte";
  import LfsBinaryCard from "$lib/components/lfs/LfsBinaryCard.svelte";
  import LoadingBar from "$lib/components/chrome/LoadingBar.svelte";
  import SideError from "$lib/components/merge/SideError.svelte";
  import SwipeDivider from "$lib/components/chrome/SwipeDivider.svelte";
  import ViewerError from "./ViewerError.svelte";
  import ViewerFrame from "./ViewerFrame.svelte";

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
    /** The texture (not its `.meta`). */
    path: string;
    before?: ModelSide | null;
    after: ModelSide;
    bust?: number;
    meta?: BinaryMeta | null;
    onfetch?: (side: "before" | "after", meta: BinarySide) => Promise<void>;
  } = $props();

  const LABEL: Record<SpriteLayer, string> = { slices: "Slices", pixels: "Pixels", pivots: "Pivots" };
  /** Tallest a texture is drawn, in px. */
  const MAX_HEIGHT = 560;

  const loader = new VersionLoad<SpriteSheet>();
  const sheet = $derived(loader.data);
  const error = $derived(loader.error);
  let imgErrors = $state<{ before: Failure | null; after: Failure | null }>({ before: null, after: null });
  let layer = $state<SpriteLayer>(untrack(() => viewerChoice(path, "sprites", SPRITE_LAYERS)));
  let mode = $state<FlatMode>("side");
  let split = $state(0.5);
  let onion = $state(0.5);
  let expanded = $state(false);
  let hover = $state<string | null>(null);
  let sizes = $state<{ before: [number, number] | null; after: [number, number] | null }>({ before: null, after: null });
  let seq = 0;

  $effect(() => {
    const token = ++seq;
    void token;
    void versionKey(repoId, path, bust, before, after);
    untrack(() => {
      imgErrors = { before: null, after: null };
      hover = null;
      sizes = { before: null, after: null };
      void loader.load(() => spriteSheet(repoId, path, before ? toVersion(before.at) : null, toVersion(after.at)));
    });
  });

  onDestroy(() => {
    seq++;
    loader.clear();
  });

  async function onImgError(k: "before" | "after", url: string) {
    const token = seq;
    imgErrors = { ...imgErrors, [k]: failure("Couldn't load texture image") };
    try {
      const r = await fetch(url);
      if (token === seq && !r.ok) {
        imgErrors = { ...imgErrors, [k]: await refusal(r) };
      }
    } catch {
      // keep fallback error message
    }
  }

  const states = $derived(sheet ? spriteStates(sheet) : new Map());
  const overlaid = $derived.by(() => {
    const { before: b, after: a } = sizes;
    return before && b && a ? overlay({ w: b[0], h: b[1] }, { w: a[0], h: a[1] }) : null;
  });
  const both = $derived(overlaid !== null);
  /** The box the two textures share in Swipe and Onion. */
  const box = $derived(mode === "side" ? null : overlaid);
  const sides = $derived([...(before ? [{ key: "before" as const, side: before }] : []), { key: "after" as const, side: after }]);
  const spritesOf = (k: "before" | "after") => (k === "before" ? (sheet?.before ?? sheet?.after ?? []) : (sheet?.after ?? []));
  const borderChanged = $derived(new Set(sheet?.changes.filter((c) => c.kinds.includes("border")).map((c) => c.name) ?? []));

  function pick(l: SpriteLayer) {
    layer = l;
    setViewerChoice(path, "sprites", l);
  }

  function shownIn(k: "before" | "after", s: Sprite) {
    const st = states.get(s.name);
    return (k === "before" && st === "added") || (k === "after" && st === "removed") ? null : (st ?? "same");
  }

  const title = $derived(
    !sheet ? "" : sheet.mode === "multiple" ? `Sprite sheet · ${sheet.after.length} slices` : sheet.mode === "single" ? "Sprite" : "Texture",
  );
</script>

<ViewerFrame kind="sprites" facts={title ? [{ text: title }] : []} bind:expanded>
  {#snippet bar()}
    <CompareModes bind:mode bind:onion enabled={both} modes={FLAT_MODES} onionLabel={before?.label ?? ""} />
    {#if sheet && sheet.mode !== "none"}
      <div class="seg" role="radiogroup" aria-label="Show">
        {#each SPRITE_LAYERS as l (l)}
          <button type="button" class="tbtn" class:on={layer === l} role="radio" aria-checked={layer === l} onclick={() => pick(l)}>{LABEL[l]}</button>
        {/each}
      </div>
    {/if}
  {/snippet}

  {#if error}
    <ViewerError message={error} />
  {:else if !sheet}
    <p class="state"><LoadingBar label="Reading the slicing…" /></p>
  {:else}
    <div class="view" style:--max-h="{MAX_HEIGHT}px">
      <div class="pages {box ? mode : 'side'}" style:--w={box?.w} style:--h={box?.h} style:--onion={onion}>
        {#each sides as { key, side } (key)}
          {@const size = sizes[key]}
          {@const imgErr = imgErrors[key]}
          {@const share = box?.[key]}
          <figure
            class="sheet {key}"
            style:width={share && `${share.w * 100}%`}
            style:height={share && `${share.h * 100}%`}
            style:--cut={share && `${(split * 100) / share.w}%`}
          >
            <figcaption>{side.label}</figcaption>
            <div class="canvas" style:max-width={size && !box ? `${(MAX_HEIGHT * size[0]) / size[1]}px` : undefined}>
              {#if imgErr}
                {#if (key === "after" ? meta?.after?.lfs : meta?.before?.lfs) && imgErr.kind === "notDownloaded"}
                  <LfsBinaryCard {path} {meta} {onfetch} />
                {:else}
                  <SideError label={side.label} error={imgErr} meta={key === "before" ? meta?.before : meta?.after} {onfetch} />
                {/if}
              {:else}
                {@const url = imageUrl(repoId, path, side.at, bust)}
                <img
                  src={url}
                  alt="{side.label} texture"
                  onload={(e) => {
                    const img = e.currentTarget as HTMLImageElement;
                    sizes[key] = [img.naturalWidth, img.naturalHeight];
                  }}
                  onerror={() => onImgError(key, url)}
                />
              {/if}
              {#if size && layer !== "pixels"}
                <svg viewBox="0 0 {size[0]} {size[1]}" preserveAspectRatio="none" aria-label="{side.label} slices">
                  {#each spritesOf(key) as s, si (si)}
                    {@const st = shownIn(key, s)}
                    {#if st}
                      {@const b = spriteBox(s, size[0], size[1])}
                      <g
                        class="sprite {st}"
                        role="img"
                        aria-label="{s.name || 'sprite'} {st}"
                        onmouseenter={() => (hover = s.name)}
                        onmouseleave={() => (hover = null)}
                      >
                        <rect x={b.left} y={b.top} width={b.width} height={b.height} vector-effect="non-scaling-stroke" />
                        {#if hover === s.name || borderChanged.has(s.name)}
                          {@const [l, bo, r, t] = s.border}
                          {#if l}<line class="nine" x1={b.left + l} x2={b.left + l} y1={b.top} y2={b.top + b.height} vector-effect="non-scaling-stroke" />{/if}
                          {#if r}<line class="nine" x1={b.left + b.width - r} x2={b.left + b.width - r} y1={b.top} y2={b.top + b.height} vector-effect="non-scaling-stroke" />{/if}
                          {#if t}<line class="nine" x1={b.left} x2={b.left + b.width} y1={b.top + t} y2={b.top + t} vector-effect="non-scaling-stroke" />{/if}
                          {#if bo}<line class="nine" x1={b.left} x2={b.left + b.width} y1={b.top + b.height - bo} y2={b.top + b.height - bo} vector-effect="non-scaling-stroke" />{/if}
                        {/if}
                        {#if layer === "pivots"}
                          <circle class="pivot" cx={b.left + s.pivot[0] * b.width} cy={b.top + (1 - s.pivot[1]) * b.height} r={Math.max(1.5, size[0] / 200)} />
                        {/if}
                      </g>
                    {/if}
                  {/each}
                </svg>
              {/if}
            </div>
          </figure>
        {/each}
        {#if both && mode === "swipe"}
          <SwipeDivider value={split} onchange={(v) => (split = v)} />
        {/if}
      </div>
      {#if hover}<div class="hover" role="status">{hover}</div>{/if}
    </div>
    <div class="cap">
      {#each spriteCaption(sheet) as p, i (i)}
        {#if i > 0}<span>·</span>{/if}
        {#if i === 0}<b>{p.text}</b>{:else}<span class={p.tone ? `d-${p.tone}` : ""}>{p.text}</span>{/if}
      {/each}
    </div>
  {/if}
</ViewerFrame>

<style>
  .state {
    margin: 12px 10px;
    font-size: 11.5px;
  }
  .err {
    color: var(--bad-ink);
  }
  .view {
    position: relative;
    overflow: auto;
    min-height: 0;
    padding: 8px 12px 12px;
    background: repeating-conic-gradient(var(--hover) 0 25%, var(--panel) 0 50%) 0 0 / 16px 16px;
  }
  .pages {
    position: relative;
    display: flex;
    gap: 12px;
    align-items: flex-start;
  }
  .pages.side > .sheet {
    flex: 1;
    min-width: 0;
  }
  .pages.swipe,
  .pages.onion {
    display: block;
    width: min(100%, var(--max-h) * var(--w) / var(--h));
    aspect-ratio: var(--w) / var(--h);
    margin: 0 auto;
  }
  .pages.swipe > .sheet,
  .pages.onion > .sheet {
    position: absolute;
    top: 0;
    left: 0;
  }
  .pages.swipe > .sheet.before {
    clip-path: inset(0 calc(100% - var(--cut)) 0 0);
  }
  .pages.swipe > .sheet.after {
    clip-path: inset(0 0 0 var(--cut));
  }
  .pages.onion > .sheet.before {
    z-index: 1;
    opacity: var(--onion);
  }
  .sheet {
    margin: 0;
  }
  figcaption {
    font: 10px var(--mono);
    color: var(--muted);
    margin-bottom: 3px;
  }
  .pages.swipe figcaption,
  .pages.onion figcaption {
    display: none;
  }
  .canvas {
    position: relative;
    margin: 0 auto;
  }
  img {
    display: block;
    width: 100%;
    height: auto;
    max-height: var(--max-h);
    object-fit: contain;
    image-rendering: pixelated;
  }
  .pages.swipe :is(.canvas, img),
  .pages.onion :is(.canvas, img) {
    height: 100%;
  }
  svg {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    overflow: visible;
  }
  .sprite rect {
    fill: transparent;
    stroke: rgb(86 180 233 / 0.85);
    stroke-width: 1;
  }
  .sprite:hover rect {
    fill: rgb(86 180 233 / 0.15);
    stroke-width: 2;
  }
  .sprite.changed rect {
    stroke: var(--warn-ink);
    stroke-width: 2;
  }
  .sprite.added rect {
    stroke: var(--add-ink);
    stroke-width: 2;
    fill: rgb(46 160 90 / 0.15);
  }
  .sprite.removed rect {
    stroke: var(--bad-ink);
    stroke-width: 2;
    stroke-dasharray: 4 3;
  }
  .nine {
    stroke: #e040fb;
    stroke-width: 1;
    stroke-dasharray: 3 2;
  }
  .pivot {
    fill: #fff;
    stroke: #111;
    stroke-width: 0.5;
  }
  .hover {
    position: sticky;
    bottom: 0;
    display: inline-block;
    margin-top: 6px;
    padding: 1px 7px;
    border-radius: 4px;
    font: 10.5px var(--mono);
    background: rgb(10 14 20 / 0.7);
    color: #f2f4f7;
  }
  .handle {
    top: 40px;
    margin-top: 0;
  }
</style>
