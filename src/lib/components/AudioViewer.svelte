<script lang="ts">
  import { onDestroy, untrack } from "svelte";
  import { type AudioInfo, audioInfo, type BinaryMeta, type BinarySide } from "$lib/api";
  import { protocolUrl, versionQuery } from "$lib/images";
  import type { ModelSide } from "$lib/model/open";
  import { toVersion } from "$lib/model/source";
  import { prefs, setViewerChoice, setVolume, viewerChoice } from "$lib/prefs.svelte";
  import { audioCaption, clock, drawWave, needsWav } from "$lib/viewers/audio";
  import { fileUrl } from "$lib/viewers/route";
  import { errorText, fetchBlobUrl, VersionPair, versionKey } from "$lib/viewers/sides.svelte";
  import LfsBinaryCard from "./LfsBinaryCard.svelte";
  import LoadingBar from "./LoadingBar.svelte";
  import SideError from "./SideError.svelte";
  import ViewerFrame from "./ViewerFrame.svelte";
  import { MediaClock } from "$lib/viewers/mediaClock.svelte";
  import Icon from "./Icon.svelte";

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
  type Side = { key: Key; side: ModelSide; info: AudioInfo; el: HTMLAudioElement; url: string };
  const AB = ["b", "a"] as const;

  const pair = new VersionPair<Side>((side, key, signal) => open(key, side, signal), release);
  /** The opened versions, earlier first; empty when the later one failed. */
  const sides = $derived(pair.after ? (pair.before ? [pair.before, pair.after] : [pair.after]) : pair.error ? [] : null);
  let playError = $state<string | null>(null);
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
    onfail: (e) => (playError = `Can't play this version: ${errorText(e)}`),
  });
  let expanded = $state(false);
  let lanes = $state<HTMLDivElement>();

  function mediaUrl(side: ModelSide) {
    if (!needsWav(path)) {
      return fileUrl(repoId, path, side.at, bust);
    }
    return protocolUrl("audio", versionQuery(repoId, path, side.at, bust));
  }

  async function open(key: Key, side: ModelSide, signal: AbortSignal): Promise<Side> {
    const info = await audioInfo(repoId, path, toVersion(side.at));
    const url = await fetchBlobUrl(mediaUrl(side), signal);
    const el = document.createElement("audio");
    el.preload = "auto";
    el.src = url;
    el.onended = () => {
      if (current()?.el === el) {
        media.stop();
        media.time = info.duration;
      }
    };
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
    if (!lanes || span === 0 || (e.target as HTMLElement).closest(".failed")) {
      return;
    }
    const r = lanes.getBoundingClientRect();
    seek(((e.clientX - r.left) / r.width) * span);
  }

  function onkey(e: KeyboardEvent) {
    if ((e.target as HTMLElement).closest("input, select")) {
      return;
    }
    if (e.key === " ") {
      e.preventDefault();
      togglePlay();
    } else if ((e.key === "a" || e.key === "b") && compare) {
      hear(e.key);
    }
  }

  function wave(node: HTMLCanvasElement, args: { peaks: [number, number][]; duration: number; span: number }) {
    let current = args;
    const draw = () => {
      const dpr = window.devicePixelRatio || 1;
      const w = node.clientWidth;
      const h = node.clientHeight;
      node.width = Math.round(w * dpr);
      node.height = Math.round(h * dpr);
      const g = node.getContext("2d");
      if (!g || w === 0) {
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

  const ext = $derived(path.slice(path.lastIndexOf(".") + 1).toUpperCase());
  const lfs = $derived(!!(meta?.after?.lfs || meta?.before?.lfs));
</script>

<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
<ViewerFrame kind="audio" label="Sound preview of {path}" minHeight={260} rows="minmax(0, 1fr) auto auto auto" bind:expanded {onkey}>
  {#snippet bar()}
    <span class="pill">{ext}{lfs ? " · LFS" : ""}</span>
  {/snippet}

  {#if !sides}
    <p class="state"><LoadingBar label="Decoding the sound…" /></p>
  {:else if error && !aInfo}
    {#if meta?.after?.lfs && /isn't downloaded/.test(error)}
      <div class="state"><LfsBinaryCard {path} {meta} {onfetch} /></div>
    {:else}
      <p class="state err" role="alert">{error}</p>
    {/if}
  {:else}
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <div class="lanes" bind:this={lanes} onclick={clickLanes} role="presentation">
      {#if beforeError && before}
        <div class="version failed"><SideError label={before.label} error={beforeError} meta={meta?.before} {onfetch} /></div>
      {/if}
      {#each sides as s (s.key)}
        <div class="version" class:heard={!compare || (ab === "a") === (s.key === "before")}>
          <span class="ln">{s.side.label} · {s.info.duration.toFixed(2)} s</span>
          {#each s.info.peaks as peaks, c (c)}
            <canvas
              class={s.key}
              class:thin={s.info.peaks.length > 1}
              use:wave={{ peaks, duration: s.info.duration, span }}
              aria-label="{s.side.label} waveform{s.info.peaks.length > 1 ? `, channel ${c + 1}` : ''}"
            ></canvas>
          {/each}
        </div>
      {/each}
      <div class="playhead" style:left="{span ? (media.time / span) * 100 : 0}%"></div>
    </div>

    <div class="transport">
      <button type="button" class="play" aria-label={media.playing ? "Pause" : "Play"} onclick={togglePlay}><Icon name={media.playing ? "pause" : "play"} /></button>
      {#if compare}
        <div class="seg" role="radiogroup" aria-label="Version heard">
          <button type="button" class="tbtn" class:on={ab === "a"} role="radio" aria-checked={ab === "a"} title="Hear {sides[0].side.label} (A)" onclick={() => hear("a")}>A</button>
          <button type="button" class="tbtn" class:on={ab === "b"} role="radio" aria-checked={ab === "b"} title="Hear {sides[1].side.label} (B)" onclick={() => hear("b")}>B</button>
        </div>
      {/if}
      <input
        type="range"
        min="0"
        max="1000"
        value={span ? Math.round((media.time / span) * 1000) : 0}
        aria-label="Position"
        oninput={(e) => seek((+e.currentTarget.value / 1000) * span)}
      />
      <span class="time">{clock(media.time, span)}</span>
      <label class="vol"
        >Volume<input
          type="range"
          min="0"
          max="1"
          step="0.01"
          value={prefs.volume}
          aria-label="Volume"
          oninput={(e) => setVolume(+e.currentTarget.value)}
        /></label
      >
    </div>

    {#if error}<p class="err note" role="alert">{error}</p>{/if}

    {#if aInfo}
      <div class="cap">
        {#each audioCaption(bInfo, aInfo) as p, i (i)}
          {#if i > 0}<span>·</span>{/if}
          {#if i === 0}<b>{p.text}</b>{:else}<span class:d-mod={p.changed}>{p.text}</span>{/if}
        {/each}
        <span>· {aInfo.codec}</span>
      </div>
    {/if}
  {/if}
</ViewerFrame>

<style>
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
    font-size: 11.5px;
  }
  .note {
    margin: 4px 10px;
  }
  .lanes {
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
    flex-direction: column;
    min-height: 60px;
    opacity: 0.55;
  }
  .version.failed {
    justify-content: center;
    opacity: 1;
  }
  .version.heard {
    opacity: 1;
  }
  .version + .version {
    border-top: 1px solid var(--line);
  }
  .ln {
    position: absolute;
    top: 3px;
    left: 8px;
    z-index: 1;
    font: 10.5px var(--mono);
    padding: 1px 6px;
    border-radius: 4px;
    background: rgb(10 14 20 / 0.55);
    color: #f2f4f7;
    pointer-events: none;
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
    width: 1px;
    background: var(--fg);
    pointer-events: none;
  }
  .transport {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 10px;
    border-top: 1px solid var(--line);
  }
  .transport input[aria-label="Position"] {
    flex: 1;
  }
  .play {
    all: unset;
    width: 24px;
    height: 24px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    background: var(--l0);
    color: #fff;
    font-size: 10px;
    cursor: default;
  }
  .play:focus-visible {
    outline: 2px solid var(--fg);
  }
  .time,
  .vol {
    font: 10.5px var(--mono);
    color: var(--muted);
    white-space: nowrap;
  }
  .vol {
    display: inline-flex;
    align-items: center;
    gap: 4px;
  }
  .vol input {
    width: 70px;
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
  .d-mod {
    color: var(--warn-ink);
  }
</style>
