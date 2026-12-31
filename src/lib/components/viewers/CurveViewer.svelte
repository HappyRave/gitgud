<script lang="ts">
  import { onDestroy, untrack } from "svelte";
  import { type ClipCurves, clipCurves, clipUsers, type CurveKey, type CurveTrack } from "$lib/api";
  import { toVersion } from "$lib/model/source";
  import type { ViewerProps } from "$lib/viewers/props";
  import { toggledSet } from "$lib/util";
  import { fileName } from "$lib/text";
  import { VersionLoad, versionKey } from "$lib/viewers/sides.svelte";
  import { setViewerChoice, viewerChoice } from "$lib/prefs.svelte";
  import { byObject, CURVE_MODES, type CurveMode, curveCaption, curvePath, initialSelection, range, trackId } from "$lib/viewers/curves";
  import { whileFreshAfter } from "$lib/whileFresh";
  import LoadingBar from "$lib/components/chrome/LoadingBar.svelte";
  import Seg from "$lib/components/chrome/Seg.svelte";
  import CaptionParts from "./CaptionParts.svelte";
  import ModelViewer from "./ModelViewer.svelte";
  import SideError from "./SideError.svelte";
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
  }: ViewerProps = $props();

  /** The lane colours, one per plotted track. */
  const COLORS = ["#0072b2", "#d55e00", "#009e73", "#cc79a7", "#e69f00", "#56b4e9", "#8c6bb1", "#999933"];
  const W = 1000;
  const H = 300;
  const PAD = 14;

  // Raw: every key of every track, never changed in place.
  const loader = new VersionLoad<ClipCurves>();
  const clip = $derived(loader.data);
  const error = $derived(loader.error);
  let users = $state<string[] | null>(null);
  let user = $state<string | null>(null);
  let selected = $state<Set<string>>(new Set());
  let mode = $state<CurveMode>(untrack(() => viewerChoice(path, "curves", CURVE_MODES)));
  let expanded = $state(false);
  let usersError = $state<string | null>(null);

  $effect(() => {
    void versionKey(repoId, path, bust, before, after);
    return untrack(() => {
      users = null;
      usersError = null;
      void loader.load(() => clipCurves(repoId, path, before ? toVersion(before.at) : null, toVersion(after.at))).then((c) => {
        if (c) {
          selected = initialSelection(c.tracks);
        }
      });
      // A search through the whole repo: not for a file only passed over, unless its 3D view shows first.
      return whileFreshAfter(
        mode === "3d" ? 0 : 200,
        () => clipUsers(repoId, path, toVersion(after.at)),
        (u) => {
          users = u;
          user = user && u.includes(user) ? user : (u[0] ?? null);
        },
        (e) => {
          users = [];
          usersError = `Couldn't search for usages: ${e}`;
        },
      );
    });
  });

  onDestroy(() => loader.clear());

  const facts = $derived(clip ? [{ text: `${clip.duration.toFixed(2)} s${clip.looping ? " · loop" : ""}` }] : []);
  const compare = $derived(!!clip && clip.keysBefore !== null);
  const effectiveMode = $derived<CurveMode>(mode === "3d" && !user ? "curves" : mode);
  const plotted = $derived(clip ? clip.tracks.filter((t) => selected.has(trackId(t))) : []);
  const MAX_KEY_DOTS = 200;
  function sampledKeys(t: CurveTrack): CurveKey[] {
    const ks = t.after ?? t.before ?? [];
    if (ks.length <= MAX_KEY_DOTS) {
      return ks;
    }
    const step = (ks.length - 1) / (MAX_KEY_DOTS - 1);
    const out: CurveKey[] = [];
    for (let i = 0; i < MAX_KEY_DOTS; i++) {
      out.push(ks[Math.round(i * step)]);
    }
    return out;
  }
  const color = (t: CurveTrack) => COLORS[plotted.indexOf(t) % COLORS.length];
  const bounds = $derived.by(() => {
    let lo = Infinity;
    let hi = -Infinity;
    for (const t of plotted) {
      for (const keys of [t.before, t.after]) {
        if (keys?.length) {
          const [a, b] = range(keys, clip?.duration ?? 1, t.approximated);
          lo = Math.min(lo, a);
          hi = Math.max(hi, b);
        }
      }
    }
    if (!Number.isFinite(lo)) {
      return [0, 1] as const;
    }
    const pad = hi - lo < 1e-6 ? 1 : (hi - lo) * 0.08;
    return [lo - pad, hi + pad] as const;
  });
  const y = (v: number) => PAD + (1 - (v - bounds[0]) / (bounds[1] - bounds[0])) * (H - 2 * PAD);
  const x = (t: number) => (clip && clip.duration > 0 ? (t / clip.duration) * W : 0);
  const ticks = $derived(clip ? Array.from({ length: 5 }, (_, i) => (i / 4) * clip!.duration) : []);
  const mark: Record<string, string> = { same: "", changed: "~", added: "+", removed: "−" };

  function toggle(t: CurveTrack) {
    selected = toggledSet(selected, trackId(t));
  }

  function pick(m: CurveMode) {
    mode = m;
    setViewerChoice(path, "curves", m);
  }

  const fmt = (v: number) => (Math.abs(v) >= 100 ? v.toFixed(0) : v.toFixed(2));
</script>

{#snippet modes()}
  {@const why = users ? "No Animator uses this clip" : "Searching for what uses this clip…"}
  <Seg
    label="Show"
    options={CURVE_MODES.map((m) =>
      m === "3d"
        ? { value: m, label: "3D", disabled: !user, title: user ? undefined : (usersError ?? why) }
        : { value: m, label: "Curves" },
    )}
    value={effectiveMode}
    onpick={pick}
  />
  {#if effectiveMode === "3d" && users && users.length > 1}
    <select aria-label="Prefab that plays this clip" bind:value={user}>
      {#each users as u (u)}<option value={u}>{fileName(u)}</option>{/each}
    </select>
  {/if}
{/snippet}

{#if clip && effectiveMode === "3d" && user}
  {@const modelBefore = before ? { label: before.label, at: before.at } : null}
  {@const modelAfter = { label: after.label, at: after.at }}
  {#key user}
    <ModelViewer {repoId} path={user} before={modelBefore} after={modelAfter} {bust} {facts} startClip={clip.name} lead={modes} bind:expanded />
  {/key}
{:else}
  <ViewerFrame kind="curves" {facts} bind:expanded bar={clip ? modes : undefined}>
    {#if error}
      <ViewerError message={error} {path} label={after.label} {meta} {onfetch} />
    {:else if !clip}
      <p class="state"><LoadingBar label="Reading the curves…" /></p>
    {:else}
      <div class="view">
        {#if before && clip.beforeError}
          <SideError label={before.label} error={clip.beforeError} meta={meta?.before} {onfetch} />
        {/if}
        <div class="editor">
          <ul class="tracks" aria-label="Tracks">
            {#each byObject(clip.tracks) as [obj, tracks] (obj)}
              <li class="obj">{obj || "(root)"}</li>
              {#each tracks as t (trackId(t))}
                <li>
                  <label class="track {t.state}">
                    <input type="checkbox" checked={selected.has(trackId(t))} onchange={() => toggle(t)} />
                    {#if selected.has(trackId(t))}<span class="sw" style:background={color(t)}></span>{/if}
                    <span class="name">{t.label}</span>
                    {#if t.state !== "same"}<b class="st">{mark[t.state]}</b>{/if}
                  </label>
                </li>
              {/each}
            {/each}
            {#each byObject(clip.flipbooks) as [obj, books] (obj)}
              <li class="obj">{obj || "(root)"}</li>
              {#each books as f (trackId(f))}
                <li class="track {f.state} flip"><span class="name">{f.label}</span>{#if f.state !== "same"}<b class="st">{mark[f.state]}</b>{/if}</li>
              {/each}
            {/each}
          </ul>
          <div class="plot">
            <div class="canvas">
              <svg viewBox="0 0 {W} {H}" preserveAspectRatio="none" aria-label="Curves">
                {#each ticks as t, i (i)}
                  <line class="grid" x1={x(t)} x2={x(t)} y1="0" y2={H} />
                {/each}
                {#each plotted as t (trackId(t))}
                  {#if t.before && (!t.after || (compare && t.state !== "same"))}
                    <path class="before" d={curvePath(t.before, clip.duration, W, y, t.approximated)} stroke={color(t)} />
                  {/if}
                  {#if t.after}
                    <path class="after" d={curvePath(t.after, clip.duration, W, y, t.approximated)} stroke={color(t)} />
                  {/if}
                {/each}
              </svg>
              {#each plotted as t (trackId(t))}
                {#each sampledKeys(t) as k, i (i)}
                  <span
                    class="key"
                    style:left="{(x(k.time) / W) * 100}%"
                    style:top="{(y(k.value) / H) * 100}%"
                    style:background={color(t)}
                    title="{t.label} {fmt(k.value)} at {k.time.toFixed(2)} s"
                  ></span>
                {/each}
              {/each}
              <div class="vals"><span>{fmt(bounds[1])}</span><span>{fmt(bounds[0])}</span></div>
            </div>
            <div class="axis">
              {#each ticks as t, i (i)}<span>{t.toFixed(2)} s</span>{/each}
            </div>
            {#each clip.flipbooks as f (trackId(f))}
              <div class="flip {f.state}" aria-label="{f.path} {f.label}">
                {#each f.after ?? f.before ?? [] as [t, name], i (i)}
                  <span class="frame" style:left="{(x(t) / W) * 100}%" title="{t.toFixed(2)} s">{name}</span>
                {/each}
              </div>
            {/each}
          </div>
        </div>
      </div>
      <div class="cap">
        {#if compare}<span>dashed = {before?.label} · solid = {after.label} ·</span>{/if}
        <CaptionParts parts={curveCaption(clip, compare)} lead={false} />
        {#if clip.tracks.some((t) => t.approximated)}<span>· quaternion rotations shown as Euler angles</span>{/if}
      </div>
    {/if}
  </ViewerFrame>
{/if}

<style>
  .view {
    display: flex;
    flex-direction: column;
    min-height: 0;
  }
  select {
    font-size: 10.5px;
    max-width: 180px;
  }
  .editor {
    flex: 1;
    display: grid;
    grid-template-columns: 180px minmax(0, 1fr);
    min-height: 0;
  }
  .tracks {
    list-style: none;
    margin: 0;
    padding: 6px 0;
    overflow-y: auto;
    border-right: 1px solid var(--line);
    font-size: 11px;
  }
  .obj {
    padding: 6px 10px 2px;
    font: 600 10px var(--mono);
    color: var(--muted);
    text-transform: uppercase;
  }
  .track {
    display: flex;
    align-items: center;
    gap: 5px;
    padding: 1px 10px;
    font-family: var(--mono);
  }
  .track input {
    margin: 0;
  }
  .sw {
    width: 8px;
    height: 8px;
    border-radius: 2px;
  }
  .name {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .st {
    font-family: var(--mono);
  }
  .track.changed .st {
    color: var(--warn-ink);
  }
  .track.added .st {
    color: var(--add-ink);
  }
  .track.removed {
    text-decoration: line-through;
  }
  .track.removed .st {
    color: var(--bad-ink);
  }
  .flip {
    position: relative;
    height: 20px;
    margin: 4px 0;
    border-top: 1px dashed var(--line);
  }
  .flip.changed {
    border-top-color: var(--warn-ink);
  }
  .frame {
    position: absolute;
    top: 2px;
    font: 10px var(--mono);
    padding: 0 4px;
    border-radius: 3px;
    background: var(--hover);
    white-space: nowrap;
  }
  .plot {
    display: flex;
    flex-direction: column;
    padding: 8px 44px 6px 10px;
    overflow: auto;
    min-height: 0;
  }
  .plot > * {
    flex: none;
  }
  .plot > .canvas {
    flex: 1 0 90px;
    position: relative;
  }
  .key {
    position: absolute;
    width: 7px;
    height: 7px;
    margin: -3.5px 0 0 -3.5px;
    border-radius: 50%;
    border: 1px solid var(--panel);
  }
  svg {
    position: absolute;
    width: 100%;
    height: 100%;
    background: var(--bg);
    border: 1px solid var(--line);
  }
  .grid {
    stroke: var(--line);
    stroke-width: 1;
    vector-effect: non-scaling-stroke;
  }
  path {
    fill: none;
    stroke-width: 2;
    vector-effect: non-scaling-stroke;
  }
  path.before {
    stroke-dasharray: 5 4;
    opacity: 0.75;
  }
  .axis {
    display: flex;
    justify-content: space-between;
    font: 10px var(--mono);
    color: var(--muted);
  }
  .vals {
    position: absolute;
    inset: 0 auto 0 100%;
    padding-left: 4px;
    display: flex;
    flex-direction: column;
    justify-content: space-between;
    font: 10px var(--mono);
    color: var(--muted);
  }
</style>
