<script lang="ts">
  import { onDestroy, untrack } from "svelte";
  import { type VideoInfo, videoInfo } from "$lib/api";
  import type { ModelSide } from "$lib/model/open";
  import { toVersion } from "$lib/model/source";
  import { prefs } from "$lib/prefs.svelte";
  import { scanFrames } from "$lib/viewers/frameScan";
  import type { ViewerProps } from "$lib/viewers/props";
  import { fileUrl } from "$lib/viewers/route";
  import { streamUrl, VersionPair, versionKey } from "$lib/viewers/sides.svelte";
  import { hasBoxes, type PlayerMeta, quality, timecode, videoCaption } from "$lib/viewers/video";
  import { FLAT_MODES, type FlatMode } from "$lib/viewers/compare";
  import CompareModes from "$lib/components/compare/CompareModes.svelte";
  import LoadingBar from "$lib/components/chrome/LoadingBar.svelte";
  import CaptionParts from "./CaptionParts.svelte";
  import PreviewCard from "./PreviewCard.svelte";
  import SideError from "./SideError.svelte";
  import SwipeDivider from "$lib/components/chrome/SwipeDivider.svelte";
  import Transport from "./Transport.svelte";
  import ViewerError from "./ViewerError.svelte";
  import ViewerFrame from "./ViewerFrame.svelte";
  import VolumeSlider from "./VolumeSlider.svelte";
  import { MediaClock } from "$lib/viewers/mediaClock.svelte";
  import Icon from "$lib/components/chrome/Icon.svelte";

  let {
    repoId,
    path,
    before = null,
    after,
    bust = 0,
    meta = null,
    onfetch,
  }: ViewerProps = $props();

  type Key = "before" | "after";
  type Side = { key: Key; side: ModelSide; url: string; info: VideoInfo | null };
  const SIDES = ["before", "after"] as const;

  const pair = new VersionPair<Side>((side, key, signal) => open(key, side, signal));
  const sides = $derived(pair.after ? { before: pair.before, after: pair.after } : null);
  const error = $derived(pair.error);
  const beforeError = $derived(pair.beforeError);
  let unplayable = $state<string | null>(null);
  let players = $state<{ before?: HTMLVideoElement; after?: HTMLVideoElement }>({});
  let metas = $state<{ before: PlayerMeta | null; after: PlayerMeta | null }>({ before: null, after: null });
  let mode = $state<FlatMode>("side");
  let split = $state(0.5);
  let onion = $state(0.5);
  /** The working copy's player leads; the older one follows it. */
  const media = new MediaClock({
    players: () => [players.after, players.before].filter((v): v is HTMLVideoElement => !!v),
    span: () => duration,
    onfail: (e) => console.error("video play:", e),
  });
  let muted = $state(true);
  let expanded = $state(false);
  let host = $state<HTMLDivElement>();
  let scan = $state<{ done: number; total: number } | null>(null);
  let spans = $state<[number, number][] | null>(null);
  /** Aborts a running frame scan: a new version, or the viewer's end. */
  let scanRun: AbortController | null = null;

  async function open(key: Key, side: ModelSide, signal: AbortSignal): Promise<Side> {
    const p = side.path ?? path;
    const info = hasBoxes(p) ? await videoInfo(repoId, p, toVersion(side.at)) : null;
    // Streamed by range from disk: a cutscene is never held whole in the webview.
    return { key, side, info, url: await streamUrl(fileUrl(repoId, p, side.at, bust), signal) };
  }

  $effect(() => {
    void versionKey(repoId, path, bust, before, after);
    untrack(() => {
      stop();
      scanRun?.abort();
      unplayable = null;
      metas = { before: null, after: null };
      spans = null;
      scan = null;
      media.time = 0;
      muted = true;
      pair.load(before, after);
    });
  });

  $effect(() => {
    const el = host;
    if (!el || typeof IntersectionObserver === "undefined") {
      return;
    }
    const io = new IntersectionObserver((entries) => {
      const [e] = entries;
      if (e && !e.isIntersecting) {
        media.stop();
      }
    });
    io.observe(el);
    return () => io.disconnect();
  });

  onDestroy(() => {
    scanRun?.abort();
    stop();
    for (const el of [players.before, players.after]) {
      if (el) {
        el.pause();
        el.removeAttribute("src");
        el.load?.();
      }
    }
    pair.clear();
  });

  const both = $derived(!!sides?.before);
  const fps = $derived(sides?.after.info?.fps ?? sides?.before?.info?.fps ?? 30);
  const duration = $derived(Math.max(metas.after?.duration ?? 0, metas.before?.duration ?? 0));

  $effect(() => {
    const v = prefs.volume;
    if (players.after) {
      players.after.volume = v;
      players.after.muted = muted;
    }
    if (players.before) {
      players.before.muted = true;
    }
  });

  function loaded(k: Key, e: Event) {
    const v = e.currentTarget as HTMLVideoElement;
    metas[k] = { width: v.videoWidth, height: v.videoHeight, duration: Number.isFinite(v.duration) ? v.duration : 0 };
  }

  function failed(k: Key, e: Event) {
    const v = e.currentTarget as HTMLVideoElement;
    if (v.error?.code === 4 || v.error?.code === 3) {
      const codec = sides?.[k]?.info?.codec;
      unplayable = codec ?? path.slice(path.lastIndexOf(".") + 1).toUpperCase();
    }
  }

  const stop = () => media.stop();
  const seek = (t: number) => media.seek(t);

  function step(dir: 1 | -1) {
    stop();
    seek(media.time + dir / fps);
  }

  function onkey(e: KeyboardEvent) {
    if (e.key === " ") {
      e.preventDefault();
      media.toggle();
    } else if (e.key === "," || e.key === ".") {
      e.preventDefault();
      step(e.key === "," ? -1 : 1);
    }
  }

  async function findDifferences() {
    if (!sides?.before) {
      return;
    }
    stop();
    scanRun?.abort();
    const run = new AbortController();
    scanRun = run;
    const { signal } = run;
    try {
      const found = await scanFrames(sides.before.url, sides.after.url, { fps, signal, onprogress: (done, total) => (scan = { done, total }) });
      signal.throwIfAborted();
      spans = found;
    } catch (err) {
      if (!signal.aborted) {
        console.error("frame scan:", err);
      }
    } finally {
      if (scanRun === run) {
        scanRun = null;
        scan = null;
      }
    }
  }

  const lfs = $derived(!!(meta?.after?.lfs || meta?.before?.lfs));
  const caption = $derived(
    sides && metas.after
      ? videoCaption(sides.before && metas.before ? { info: sides.before.info, meta: metas.before } : null, {
          info: sides.after.info,
          meta: metas.after,
        })
      : [],
  );
</script>

<div class="viewer-host" bind:this={host}>
<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
<ViewerFrame
  kind="video"
  label="Video preview of {path}"
  rows="minmax(0, 1fr) auto auto"
  facts={metas.after ? [{ text: `${quality(metas.after.height)}${lfs ? " · LFS" : ""}` }] : []}
  bind:expanded
  {onkey}
>
  {#snippet bar()}
    <CompareModes bind:mode bind:onion enabled={both} modes={FLAT_MODES} onionLabel={before?.label ?? ""} />
    {#if both && !error && !unplayable}
      {#if scan}
        <span>Comparing frames… {scan.done} / {scan.total}</span>
        <button type="button" class="tbtn solo" onclick={() => scanRun?.abort()}>Cancel</button>
      {:else if spans}
        <span class:d-mod={spans.length > 0} title={spans.length ? "Marked on the position bar" : undefined}
          >{spans.length ? `frames differ in ${spans.length} ${spans.length === 1 ? "stretch" : "stretches"}` : "every sampled frame matches"}</span
        >
      {:else}
        <button type="button" class="tbtn solo" onclick={findDifferences}>Find where frames differ</button>
      {/if}
    {/if}
  {/snippet}

  {#if error}
    <ViewerError message={error} {path} label={after.label} {meta} {onfetch} />
  {:else if !sides}
    <p class="state"><LoadingBar label="Loading the video…" /></p>
  {:else if unplayable}
    <PreviewCard
      {repoId}
      {path}
      title="{unplayable} can't play here"
      lines={["gitgud's webview plays H.264, VP8 and VP9; HEVC and AV1 depend on this machine, ProRes never plays."]}
      sides={[...(before ? [before] : []), after]}
    />
  {:else}
    <div class="stage sheets stacked {both ? mode : 'side'}" style:--cut="{split * 100}%" style:--onion={onion}>
      {#each SIDES as k (k)}
        {@const s = sides[k]}
        {#if k === "before" && beforeError && before}
          <div class="player failed"><SideError label={before.label} error={beforeError} meta={meta?.before} {onfetch} /></div>
        {:else if s}
          <div class="player sheet {k}">
            <span class="lbl sheet-label on-picture">{s.side.label}</span>
            <!-- svelte-ignore a11y_media_has_caption -->
            <video
              bind:this={players[k]}
              src={s.url}
              muted
              playsinline
              preload="auto"
              aria-label="{s.side.label} video"
              onloadedmetadata={(e) => loaded(k, e)}
              onerror={(e) => failed(k, e)}
            ></video>
          </div>
        {/if}
      {/each}
      {#if both && mode === "swipe"}
        <SwipeDivider value={split} onchange={(v) => (split = v)} host={() => players.after?.parentElement} inset={8} />
      {/if}
    </div>

    <Transport
      playing={media.playing}
      time={media.time}
      span={duration}
      clock="{timecode(media.time)} / {timecode(duration)}"
      ontoggle={() => media.toggle()}
      onseek={seek}
    >
      {#snippet controls()}
        <button type="button" class="tbtn solo" aria-label="Previous frame" title="Previous frame (,)" onclick={() => step(-1)}><Icon name="stepBack" /></button>
        <button type="button" class="tbtn solo" aria-label="Next frame" title="Next frame (.)" onclick={() => step(1)}><Icon name="stepForward" /></button>
      {/snippet}
      {#snippet marks()}
        {#each spans ?? [] as [a, b], i (i)}
          <span class="mark" style:left="{a * 100}%" style:width="{Math.max(0.5, (b - a) * 100)}%"></span>
        {/each}
      {/snippet}
      {#snippet end()}
        <button type="button" class="tbtn solo" aria-pressed={!muted} aria-label={muted ? "Unmute" : "Mute"} onclick={() => (muted = !muted)}
          ><Icon name={muted ? "mute" : "volume"} /></button
        >
        <VolumeSlider />
      {/snippet}
    </Transport>

    <div class="cap"><CaptionParts parts={caption} /></div>
  {/if}
</ViewerFrame>
</div>

<style>
  .stage {
    position: relative;
    display: flex;
    gap: 8px;
    min-height: 0;
    overflow: hidden;
    padding: 8px;
    background: #0d1117;
  }
  .stage.side > .player {
    flex: 1;
  }
  .stage.swipe,
  .stage.onion {
    grid-template: minmax(0, 1fr) / minmax(0, 1fr);
  }
  .player {
    position: relative;
    min-width: 0;
    min-height: 0;
    display: grid;
  }
  .player.failed {
    flex: 1;
    place-items: center;
  }
  video {
    width: 100%;
    height: 100%;
    min-height: 0;
    object-fit: contain;
    background: #000;
  }
  .lbl {
    position: absolute;
    top: 6px;
    left: 6px;
    z-index: 1;
  }
  .stage :global(.swipe-line) {
    top: 8px;
    bottom: 8px;
  }
  .stage :global(.swipe-line)::before {
    background: #fff;
  }
  .mark {
    position: absolute;
    top: 50%;
    height: 8px;
    margin-top: -4px;
    background: var(--warn-ink);
    opacity: 0.6;
    border-radius: 2px;
    pointer-events: none;
  }
</style>
