<script lang="ts">
  import { onDestroy, untrack } from "svelte";
  import { type BinaryMeta, type BinarySide, type VideoInfo, videoInfo } from "$lib/api";
  import type { ModelSide } from "$lib/model/open";
  import { toVersion } from "$lib/model/source";
  import { prefs, setVolume } from "$lib/prefs.svelte";
  import { fileUrl } from "$lib/viewers/route";
  import { streamUrl, VersionPair, versionKey } from "$lib/viewers/sides.svelte";
  import {
    diffSpans,
    frameDifference,
    hasBoxes,
    type PlayerMeta,
    quality,
    sampleTimes,
    timecode,
    videoCaption,
  } from "$lib/viewers/video";
  import { FLAT_MODES, type FlatMode } from "$lib/viewers/compare";
  import CompareModes from "$lib/components/compare/CompareModes.svelte";
  import LfsBinaryCard from "$lib/components/lfs/LfsBinaryCard.svelte";
  import LoadingBar from "$lib/components/chrome/LoadingBar.svelte";
  import PreviewCard from "./PreviewCard.svelte";
  import SideError from "$lib/components/merge/SideError.svelte";
  import SwipeDivider from "$lib/components/chrome/SwipeDivider.svelte";
  import ViewerError from "./ViewerError.svelte";
  import ViewerFrame from "./ViewerFrame.svelte";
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
  }: {
    repoId: number;
    path: string;
    before?: ModelSide | null;
    after: ModelSide;
    bust?: number;
    meta?: BinaryMeta | null;
    onfetch?: (side: "before" | "after", meta: BinarySide) => Promise<void>;
  } = $props();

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
    // The protocol is another origin: without CORS, the drawn frames taint the canvas.
    const make = (url: string) =>
      Object.assign(document.createElement("video"), { crossOrigin: "anonymous", src: url, muted: true, preload: "auto" });
    const a = make(sides.before.url);
    const b = make(sides.after.url);
    // Settles on `ok`, or rejects on the player's error or the scan's abort: a failed seek must not hang.
    const once = (v: HTMLVideoElement, ok: string) =>
      new Promise<void>((resolve, reject) => {
        const done = (fn: () => void) => () => {
          v.removeEventListener(ok, onOk);
          v.removeEventListener("error", onError);
          signal.removeEventListener("abort", onAbort);
          fn();
        };
        const onOk = done(resolve);
        const onError = done(() => reject(new Error(v.error?.message || "the video can't be read")));
        const onAbort = done(() => reject(signal.reason));
        v.addEventListener(ok, onOk);
        v.addEventListener("error", onError);
        signal.addEventListener("abort", onAbort);
      });
    try {
      await Promise.all([a.readyState >= 1 ? null : once(a, "loadedmetadata"), b.readyState >= 1 ? null : once(b, "loadedmetadata")]);
      const aDur = Number.isFinite(a.duration) ? a.duration : 0;
      const bDur = Number.isFinite(b.duration) ? b.duration : 0;
      const minDur = Math.min(aDur, bDur);
      if (minDur <= 0) {
        spans = [];
        return;
      }
      const times = sampleTimes(minDur, fps);
      const w = 96;
      const h = Math.max(1, Math.round((w * (b.videoHeight || 9)) / (b.videoWidth || 16)));
      const canvas = Object.assign(document.createElement("canvas"), { width: w, height: h });
      const g = canvas.getContext("2d", { willReadFrequently: true });
      if (!g) {
        throw new Error("No 2D canvas to compare frames on");
      }
      const grab = async (v: HTMLVideoElement, t: number) => {
        if (Math.abs(v.currentTime - t) >= 1e-4 || v.readyState < 2) {
          const seeked = once(v, "seeked");
          v.currentTime = t;
          await seeked;
        }
        g.drawImage(v, 0, 0, w, h);
        return g.getImageData(0, 0, w, h).data;
      };
      const scores: number[] = [];
      scan = { done: 0, total: times.length };
      for (const t of times) {
        const fa = await grab(a, t);
        const fb = await grab(b, t);
        scores.push(frameDifference(fa, fb));
        scan = { done: scores.length, total: times.length };
      }
      const scale = duration > 0 ? minDur / duration : 1;
      spans = diffSpans(scores).map(([s, e]) => [s * scale, e * scale] as [number, number]);
    } catch (err) {
      if (!signal.aborted) {
        console.error("frame scan:", err);
      }
    } finally {
      // The hidden players hold decoders until their source goes.
      a.removeAttribute("src");
      a.load?.();
      b.removeAttribute("src");
      b.load?.();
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
    {#if meta?.after?.lfs && error.kind === "notDownloaded"}
      <div class="state"><LfsBinaryCard {path} {meta} {onfetch} /></div>
    {:else}
      <ViewerError message={error} />
    {/if}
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
    <div class="stage {both ? mode : 'side'}" style:--split={split} style:--onion={onion}>
      {#each SIDES as k (k)}
        {@const s = sides[k]}
        {#if k === "before" && beforeError && before}
          <div class="player failed"><SideError label={before.label} error={beforeError} meta={meta?.before} {onfetch} /></div>
        {:else if s}
          <div class="player {k}">
            <span class="lbl">{s.side.label}</span>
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

    <div class="transport">
      <button type="button" class="play" aria-label={media.playing ? "Pause" : "Play"} onclick={() => media.toggle()}
        ><Icon name={media.playing ? "pause" : "play"} /></button
      >
      <button type="button" class="tbtn solo" aria-label="Previous frame" title="Previous frame (,)" onclick={() => step(-1)}><Icon name="stepBack" /></button>
      <button type="button" class="tbtn solo" aria-label="Next frame" title="Next frame (.)" onclick={() => step(1)}><Icon name="stepForward" /></button>
      <div class="scrub">
        {#each spans ?? [] as [a, b], i (i)}
          <span class="mark" style:left="{a * 100}%" style:width="{Math.max(0.5, (b - a) * 100)}%"></span>
        {/each}
        <input
          type="range"
          min="0"
          max="1000"
          value={duration ? Math.round((media.time / duration) * 1000) : 0}
          aria-label="Position"
          oninput={(e) => seek((+e.currentTarget.value / 1000) * duration)}
        />
      </div>
      <span class="time">{timecode(media.time)} / {timecode(duration)}</span>
      <button type="button" class="tbtn solo" aria-pressed={!muted} aria-label={muted ? "Unmute" : "Mute"} onclick={() => (muted = !muted)}
        ><Icon name={muted ? "mute" : "volume"} /></button
      >
      <input
        type="range"
        class="vol"
        min="0"
        max="1"
        step="0.01"
        value={prefs.volume}
        aria-label="Volume"
        oninput={(e) => setVolume(+e.currentTarget.value)}
      />
    </div>

    <div class="cap">
      {#each caption as p, i (i)}
        {#if i > 0}<span>·</span>{/if}
        {#if i === 0}<b>{p.text}</b>{:else}<span class:d-mod={p.changed}>{p.text}</span>{/if}
      {/each}
    </div>
  {/if}
</ViewerFrame>

<style>
  /* The picture needs the room more. */
  :global(.viewer.short) > .cap {
    display: none;
  }
  .state {
    margin: 12px 10px;
    font-size: 11.5px;
  }
  .err {
    color: var(--bad-ink);
  }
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
    display: grid;
    grid-template: minmax(0, 1fr) / minmax(0, 1fr);
  }
  .stage.swipe > .player,
  .stage.onion > .player {
    grid-area: 1 / 1;
  }
  .stage.swipe > .player.after {
    clip-path: inset(0 0 0 calc(var(--split) * 100%));
  }
  .stage.onion > .player.before {
    z-index: 1;
    opacity: var(--onion);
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
    font: 10.5px var(--mono);
    padding: 1px 6px;
    border-radius: 4px;
    background: rgb(10 14 20 / 0.6);
    color: #f2f4f7;
    pointer-events: none;
  }
  .stage.swipe .lbl,
  .stage.onion .lbl {
    display: none;
  }
  .stage :global(.swipe-line) {
    top: 8px;
    bottom: 8px;
  }
  .stage :global(.swipe-line)::before {
    background: #fff;
  }
  .transport {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 6px 10px;
    border-top: 1px solid var(--line);
  }
  .scrub {
    position: relative;
    flex: 1;
    display: flex;
    align-items: center;
  }
  .scrub input {
    width: 100%;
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
  .time {
    font: 10.5px var(--mono);
    color: var(--muted);
    white-space: nowrap;
  }
  .vol {
    width: 70px;
  }
</style>
