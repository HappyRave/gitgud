<script lang="ts">
  import { onDestroy, untrack } from "svelte";
  import { type AudioInfo, audioInfo } from "$lib/api";
  import { protocolUrl, versionQuery } from "$lib/images";
  import type { ModelSide } from "$lib/model/open";
  import { toVersion } from "$lib/model/source";
  import { prefs, setViewerChoice, viewerChoice } from "$lib/prefs.svelte";
  import { audioCaption, audioFacts, clock, drawWave, needsWav } from "$lib/viewers/audio";
  import { fileUrl } from "$lib/viewers/route";
  import { type Failure, failure } from "$lib/failure";
  import type { ViewerProps } from "$lib/viewers/props";
  import { fetchBlobUrl, VersionPair, versionKey } from "$lib/viewers/sides.svelte";
  import LoadingBar from "$lib/components/chrome/LoadingBar.svelte";
  import Seg from "$lib/components/chrome/Seg.svelte";
  import CaptionParts from "./CaptionParts.svelte";
  import SideError from "./SideError.svelte";
  import Transport from "./Transport.svelte";
  import ViewerError from "./ViewerError.svelte";
  import ViewerFrame from "./ViewerFrame.svelte";
  import VolumeSlider from "./VolumeSlider.svelte";
  import { MediaClock } from "$lib/viewers/mediaClock.svelte";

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
  type Side = { key: Key; side: ModelSide; info: AudioInfo; el: HTMLAudioElement; url: string };
  const AB = ["b", "a"] as const;

  const pair = new VersionPair<Side>((side, key, signal) => open(key, side, signal), release);
  /** The opened versions, earlier first; empty when the later one failed. */
  const sides = $derived(pair.after ? (pair.before ? [pair.before, pair.after] : [pair.after]) : pair.error ? [] : null);
  let playError = $state.raw<Failure | null>(null);
  const error = $derived(pair.error ?? playError);
  const beforeError = $derived(pair.beforeError);
  let ab = $state<"a" | "b">(untrack(() => viewerChoice(path, "ab", AB)));
  /** Only the version heard (A or B) plays. */
  const media = new MediaClock({
    players: () => {
      const s = current();
      return s ? [s.el] : [];
    },
    span: () => span,
    onfail: (e) => (playError = failure(`Can't play this version: ${failure(e)}`)),
  });
  let expanded = $state(false);
  let lanes = $state<HTMLDivElement>();
  let host = $state<HTMLDivElement>();

  function mediaUrl(side: ModelSide) {
    const p = side.path ?? path;
    if (!needsWav(p)) {
      return fileUrl(repoId, p, side.at, bust);
    }
    return protocolUrl("audio", versionQuery(repoId, p, side.at, bust));
  }

  async function open(key: Key, side: ModelSide, signal: AbortSignal): Promise<Side> {
    const info = await audioInfo(repoId, side.path ?? path, toVersion(side.at));
    const url = await fetchBlobUrl(mediaUrl(side), signal);
    const el = document.createElement("audio");
    el.preload = "auto";
    el.src = url;
    return { key, side, info, el, url };
  }

  function release(s: Side) {
    s.el.pause();
    s.el.removeAttribute("src");
    s.el.load?.();
    URL.revokeObjectURL(s.url);
  }

  $effect(() => {
    void versionKey(repoId, path, bust, before, after);
    untrack(() => {
      media.stop();
      media.time = 0;
      playError = null;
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
    media.stop();
    pair.clear();
  });

  const span = $derived(Math.max(0, ...(sides ?? []).map((s) => s.info.duration)));
  const compare = $derived((sides?.length ?? 0) === 2);
  const current = () => (sides ? (compare && ab === "a" ? sides[0] : sides[sides.length - 1]) : undefined);
  const bInfo = $derived(compare && sides ? sides[0].info : null);
  const aInfo = $derived(sides?.length ? sides[sides.length - 1].info : null);

  $effect(() => {
    const v = prefs.volume;
    for (const s of sides ?? []) {
      s.el.volume = v;
    }
  });

  /** Switches the version heard at the same position, still playing if it was. */
  function hear(which: "a" | "b") {
    if (which === ab) {
      return;
    }
    playError = null;
    const was = media.playing;
    if (was) {
      const t = current()?.el.currentTime;
      if (t !== undefined) {
        media.time = t;
      }
      media.stop();
    }
    ab = which;
    setViewerChoice(path, "ab", which);
    if (was) {
      const nextDur = current()?.info.duration ?? 0;
      if (nextDur === 0 || media.time < nextDur - 0.01) {
        media.start();
      }
    }
  }

  function togglePlay() {
    playError = null;
    media.toggle();
  }

  const seek = (t: number) => media.seek(t);

  function clickLanes(e: MouseEvent) {
    const waves = lanes?.querySelector(".waves");
    if (!waves || span === 0 || (e.target as HTMLElement).closest(".failed")) {
      return;
    }
    const r = waves.getBoundingClientRect();
    seek((Math.max(0, e.clientX - r.left) / r.width) * span);
  }

  function onkey(e: KeyboardEvent) {
    const key = e.key.toLowerCase();
    if (key === " ") {
      e.preventDefault();
      togglePlay();
    } else if ((key === "a" || key === "b") && compare) {
      e.preventDefault();
      hear(key);
    }
  }

  function wave(node: HTMLCanvasElement, args: { peaks: [number, number][]; duration: number; span: number }) {
    let current = args;
    const draw = () => {
      const w = node.clientWidth;
      const h = node.clientHeight;
      if (w === 0 || h === 0) {
        return;
      }
      const dpr = window.devicePixelRatio || 1;
      node.width = Math.round(w * dpr);
      node.height = Math.round(h * dpr);
      const g = node.getContext("2d");
      if (!g) {
        return;
      }
      g.setTransform(dpr, 0, 0, dpr, 0, 0);
      drawWave(g, current.peaks, w, h, current.duration, current.span, getComputedStyle(node).color);
    };
    const ro = new ResizeObserver(draw);
    ro.observe(node);
    draw();
    return {
      update(next: typeof args) {
        current = next;
        draw();
      },
      destroy: () => ro.disconnect(),
    };
  }

  const lfs = $derived(!!(meta?.after?.lfs || meta?.before?.lfs));
</script>

<div class="viewer-host" bind:this={host}>
<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
<ViewerFrame
  kind="audio"
  label="Sound preview of {path}"
  rows="minmax(0, 1fr) auto auto auto"
  facts={aInfo ? audioFacts(bInfo, aInfo) : []}
  bind:expanded
  {onkey}
>
  {#if !sides}
    <p class="state"><LoadingBar label="Decoding the sound…" /></p>
  {:else if error && !aInfo}
    <ViewerError message={error} {path} label={after.label} {meta} {onfetch} />
  {:else}
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <div class="lanes" bind:this={lanes} onclick={clickLanes} role="presentation">
      {#if beforeError && before}
        <div class="version failed"><SideError label={before.label} error={beforeError} meta={meta?.before} {onfetch} /></div>
      {/if}
      {#each sides as s (s.key)}
        <div class="version" class:heard={!compare || (ab === "a") === (s.key === "before")}>
          <span class="ln on-picture cut" title={s.side.label}>{s.side.label} · {s.info.duration.toFixed(2)} s</span>
          <div class="waves">
            {#each s.info.peaks as peaks, c (c)}
              <canvas
                class={s.key}
                class:thin={s.info.peaks.length > 1}
                use:wave={{ peaks, duration: s.info.duration, span }}
                aria-label="{s.side.label} waveform{s.info.peaks.length > 1 ? `, channel ${c + 1}` : ''}"
              ></canvas>
            {/each}
          </div>
        </div>
      {/each}
      <div class="playhead" style:--at={span ? media.time / span : 0}></div>
    </div>

    <Transport playing={media.playing} time={media.time} {span} clock={clock(media.time, span)} ontoggle={togglePlay} onseek={seek}>
      {#snippet controls()}
        {#if compare}
          <Seg
            label="Version heard"
            options={[
              { value: "a", label: "A", title: `Hear ${sides[0].side.label} (A)` },
              { value: "b", label: "B", title: `Hear ${sides[1].side.label} (B)` },
            ]}
            value={ab}
            onpick={hear}
          />
        {/if}
      {/snippet}
      {#snippet end()}
        <label class="vol">Volume<VolumeSlider /></label>
      {/snippet}
    </Transport>

    {#if error}<ViewerError message={error} className="err note" />{/if}

    {#if aInfo}
      <div class="cap">
        <CaptionParts parts={audioCaption(bInfo, aInfo)} />
        <span>· {aInfo.codec}{lfs ? " · LFS" : ""}</span>
      </div>
    {/if}
  {/if}
</ViewerFrame>
</div>

<style>
  .viewer-host {
    display: contents;
  }
  .lanes {
    --labels: 136px;
    position: relative;
    display: flex;
    flex-direction: column;
    min-height: 0;
    padding: 6px 0;
    cursor: text;
  }
  .version {
    position: relative;
    flex: 1;
    display: flex;
    align-items: center;
    min-height: 0;
  }
  .version.failed {
    justify-content: center;
  }
  .waves {
    flex: 1;
    align-self: stretch;
    display: flex;
    flex-direction: column;
    min-width: 0;
  }
  .version:not(.heard) > .waves {
    opacity: 0.45;
  }
  .version + .version {
    border-top: 1px solid var(--line);
  }
  .ln {
    flex: none;
    box-sizing: border-box;
    width: calc(var(--labels) - 12px);
    margin: 0 6px;
    text-align: center;
  }
  canvas {
    flex: 1;
    display: block;
    width: 100%;
    min-height: 0;
  }
  canvas.before {
    color: var(--l1);
  }
  canvas.after {
    color: var(--l0);
  }
  .playhead {
    position: absolute;
    top: 0;
    bottom: 0;
    left: calc(var(--labels) + (100% - var(--labels)) * var(--at));
    width: 1px;
    background: var(--fg);
    pointer-events: none;
  }
  .vol {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font: 10.5px var(--mono);
    color: var(--muted);
    white-space: nowrap;
  }
</style>
