<script lang="ts">
  import { onDestroy, type Snippet, untrack } from "svelte";
  import type { Object3D } from "three";
  import { type Failure, failure } from "$lib/failure";
  import { type Change, type MergeSource, type ModelStats, stats, TINT } from "$lib/model/compare";
  import { disposeLoadedModel, modelCache } from "$lib/model/cache";
  import type { ModelSide, Opened } from "$lib/model/open";
  import type { Summary } from "$lib/model/progress";
  import type { CompareMode, ModelStage } from "$lib/model/stage";
  import { prefs, setModelPlaying, setModelShading, setShaderBase, shaderBase } from "$lib/prefs.svelte";
  import { type BaseSlots, mergeBases } from "$lib/model/approximations";
  import { plural } from "$lib/text";
  import { FLAT_MODES } from "$lib/viewers/compare";
  import type { ViewerProps } from "$lib/viewers/props";
  import type { Fact } from "$lib/viewers/slot.svelte";
  import CompareModes from "$lib/components/compare/CompareModes.svelte";
  import LfsBinaryCard from "$lib/components/lfs/LfsBinaryCard.svelte";
  import LoadingBar from "$lib/components/chrome/LoadingBar.svelte";
  import Seg from "$lib/components/chrome/Seg.svelte";
  import SideError from "./SideError.svelte";
  import SwipeDivider from "$lib/components/chrome/SwipeDivider.svelte";
  import Transport from "./Transport.svelte";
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
    opener,
    chrome,
    startClip = null,
    merged = false,
    sources = null,
    variant = "",
    lead,
    facts,
    expanded = $bindable(false),
  }: ViewerProps & {
    /** Builds each side's model instead of loading `path` (the material viewer's ball). */
    opener?: (side: ModelSide) => Promise<Opened>;
    /** Replaces the view's own controls; shading stays Textured and the counts are hidden. */
    chrome?: Snippet;
    /** The clip selected once the model loads, when it has one by that name. */
    startClip?: string | null;
    /** Offers the Merged mode next to Side by side (scenes, R7 decision 10). */
    merged?: boolean;
    /** One model tinted by merge source in the Changes shading, by name path (R9's result). */
    sources?: Map<string, MergeSource> | null;
    /** Anything else the models depend on (the material ball's shape): a change reloads them in the same stage. */
    variant?: string;
    /** Controls put first in the toolbar, by a viewer that switches to this one. */
    lead?: Snippet;
    /** Said beside the file's name instead of the counts. */
    facts?: Fact[];
    expanded?: boolean;
  } = $props();

  let canvas = $state<HTMLCanvasElement>();
  let viewport = $state<HTMLDivElement>();
  let stage: ModelStage | null = null;
  let isVisible = true;
  let loading = $state(true);
  /** Shown, with meshes still arriving. */
  let filling = $state(false);
  let status = $state<Summary>({ label: "Loading model…", value: null });
  let errors = $state<{ before: Failure | null; after: Failure | null }>({ before: null, after: null });
  let lfsMissing = $state(false);
  let single = $state(true);
  // Raw: each change holds a three.js object, which must never be proxied.
  let changes = $state.raw<Change[]>([]);
  let counts = $state<{ before: ModelStats | null; after: ModelStats | null }>({ before: null, after: null });
  let notes = $state<string[]>([]);
  /** Custom shaders shown as standard lit, with the textures a base map can come from. */
  let approx = $state<string[]>([]);
  let bases = $state<Record<string, BaseSlots>>({});
  let notesOpen = $state(false);
  let clips = $state<{ name: string; duration: number }[]>([]);
  let clip = $state<string | null>(null);
  let time = $state(0);
  let mode = $state<CompareMode>("side");
  let wire = $state(false);
  let split = $state(0.5);
  let onion = $state(0.45);
  let changedOnly = $state(false);
  let filter = $state("");
  let seq = 0;

  const BIG_MESH = 1_000_000;
  const duration = $derived(clips.find((c) => c.name === clip)?.duration ?? 0);
  const big = $derived((counts.after?.triangles ?? 0) > BIG_MESH);
  const fmt = (n: number) => n.toLocaleString("en-US");
  const warnings = $derived(notes.length + approx.length + (errors.before ? 1 : 0));

  const countsText = (n: ModelStats) =>
    [
      plural(n.meshes, "object"),
      plural(n.triangles, "triangle"),
      plural(n.vertices, "vertex", "vertices"),
      plural(n.materials, "material"),
      plural(n.textures, "texture"),
    ].join(" · ");

  function delta(a: number | undefined, b: number): string {
    if (a === undefined || a === b) {
      return "";
    }
    return b > a ? `+${fmt(b - a)}` : `−${fmt(a - b)}`;
  }

  /** The load under way: aborted by the next one, or the viewer's end, so it asks for nothing more. */
  let run: AbortController | null = null;

  async function load(token: number, signal: AbortSignal) {
    // Read now: props are live, and after an await they may already be the next file's.
    const at = { repoId, path, before, after, bust, opener };
    const [{ openSide }, { LoadProgress }, { preferNewest }] = await Promise.all([
      import("$lib/model/open"),
      import("$lib/model/progress"),
      import("$lib/model/fbxPool"),
    ]);
    if (token !== seq) {
      return;
    }
    preferNewest();
    const progress = new LoadProgress();
    progress.onchange = (s) => {
      if (token === seq) {
        status = s;
      }
    };
    signal.addEventListener("abort", () => progress.cancel(), { once: true });
    const piece = (o: Object3D) => {
      if (token === seq) {
        stage?.added(o);
      }
    };
    // The stage gets ready while the sides' structure is read: both are waited on before anything shows.
    const staged = stage ? Promise.resolve() : import("$lib/model/stage");
    const [b, a]: [Opened | null, Opened] = await Promise.all([
      at.before
        ? at.opener
          ? at.opener(at.before)
          : openSide(at.repoId, at.before.path ?? at.path, at.before, at.bust, progress, piece, signal)
        : Promise.resolve(null),
      at.opener ? at.opener(at.after) : openSide(at.repoId, at.after.path ?? at.path, at.after, at.bust, progress, piece, signal),
    ]);
    const stageModule = await staged;
    if (token !== seq) {
      disposeLoadedModel(b?.model);
      disposeLoadedModel(a.model);
      return;
    }
    errors = { before: b?.error?.kind === "notInVersion" ? null : (b?.error ?? null), after: a.error };
    lfsMissing = errors.before?.kind === "notDownloaded" || errors.after?.kind === "notDownloaded";
    if (!a.model || !canvas) {
      disposeLoadedModel(b?.model);
      disposeLoadedModel(a.model);
      stage?.clear();
      loading = false;
      return;
    }
    if (!stage && stageModule) {
      stage = new stageModule.ModelStage(canvas);
      stage.ontime = (t) => (time = t);
      stage.setActive(isVisible && !document.hidden);
      resize();
    }
    if (!stage) {
      return;
    }
    const growing = !!(b?.load || a.load);
    stage.setSources(untrack(() => sources));
    stage.pairRoots = !!at.before && (at.before.path ?? at.path) !== (at.after.path ?? at.path);
    stage.setModels(b?.model ?? null, a.model, growing);
    single = stage.single;
    // A scene shows at once and fills in; what depends on all of it waits until then.
    changes = [];
    counts = { before: null, after: null };
    notes = [];
    approx = [];
    bases = {};
    clips = [];
    clip = null;
    loading = false;
    filling = growing;
    sync();
    try {
      if (growing) {
        // Let the placeholders paint before hundreds of requests take the main thread.
        await new Promise((resolve) => requestAnimationFrame(() => setTimeout(resolve)));
        if (token !== seq) {
          return;
        }
        await Promise.all([b?.load?.(), a.load?.()]);
      }
    } catch (e) {
      if (token === seq) {
        errors = { ...errors, after: failure(e) };
        filling = false;
      }
      return;
    }
    if (token !== seq) {
      return;
    }
    if (growing) {
      stage.refresh();
      // It was framed on the placeholders, which only mark where meshes sit, not their size.
      if (!stage.cameraMoved) {
        stage.frameAll();
      }
    }
    filling = false;
    changes = stage.comparison.changes;
    counts = { before: b?.model ? stats(b.model.root) : null, after: stats(a.model.root) };
    approx = [...new Set([...(b?.model?.approximated ?? []), ...a.model.approximated])];
    bases = mergeBases(b?.model?.bases, a.model.bases);
    const found = [...a.model.missing];
    const disk = Math.max(a.model.fromDisk ?? 0, b?.model?.fromDisk ?? 0);
    if (disk > 0) {
      found.push(`${fmt(disk)} ignored ${disk === 1 ? "file" : "files"} read from disk for both versions`);
    }
    if (counts.after && counts.after.triangles > BIG_MESH) {
      found.push(`Large model (${fmt(counts.after.triangles)} triangles): reduced performance, wireframe disabled.`);
    }
    notes = [...new Set(found)];
    clips = stage.clips().map((c) => ({ name: c.name, duration: c.duration }));
    clip = stage.clip;
    if (startClip && startClip !== clip && clips.some((c) => c.name === startClip)) {
      stage.setClip(startClip);
      clip = startClip;
    }
    time = 0;
    sync();
    loading = false;
  }

  const inputs = $derived(JSON.stringify([repoId, path, before, after, bust, variant]));

  function reload() {
    loading = true;
    filling = false;
    filter = "";
    changesShown = CHANGES_STEP;
    notesOpen = false;
    status = { label: "Loading model…", value: null };
    run?.abort();
    run = new AbortController();
    const token = ++seq;
    load(token, run.signal).catch((e) => {
      if (token === seq) {
        errors = { ...errors, after: failure(e) };
        loading = false;
        filling = false;
      }
    });
  }

  $effect(() => {
    void inputs;
    // Only the key: `load` reads the props themselves, which a parent may pass as new, equal objects.
    untrack(reload);
  });

  /** The base map shown for `shader`: the one picked for it, else the automatic one. */
  function baseOf(shader: string): string {
    const b = bases[shader];
    const picked = shaderBase(shader);
    return picked && b.slots.includes(picked) ? picked : (b.auto ?? b.slots[0]);
  }

  function pickBase(shader: string, property: string) {
    setShaderBase(shader, property);
    reload();
  }

  function sync() {
    if (!stage) {
      return;
    }
    stage.mode = single ? "side" : mode;
    stage.wire = wire && !big;
    stage.split = split;
    stage.playing = prefs.modelPlaying && duration > 0;
    stage.setOnion(onion);
    stage.setDimUnchanged(changedOnly && !single && !chrome && prefs.modelShading === "changes");
    stage.setShading(shown);
    stage.invalidate();
  }

  $effect(() => {
    void [mode, wire, big, split, onion, prefs.modelShading, prefs.modelPlaying, single, duration, changedOnly];
    sync();
  });

  $effect(() => {
    const s = sources;
    untrack(() => stage?.setSources(s));
  });

  function resize() {
    if (!stage || !viewport) {
      return;
    }
    const w = viewport.clientWidth;
    const h = viewport.clientHeight;
    if (w > 0 && h > 0) {
      stage.resize(w, h);
    }
  }

  let releaseCache: (() => void) | null = null;

  function setCacheRetained(keep: boolean) {
    if (keep && !releaseCache) {
      releaseCache = modelCache.retain();
    } else if (!keep && releaseCache) {
      releaseCache();
      releaseCache = null;
    }
  }

  $effect(() => {
    if (!viewport) {
      setCacheRetained(false);
      return;
    }
    setCacheRetained(true);
    const ro = new ResizeObserver(resize);
    ro.observe(viewport);
    const io = new IntersectionObserver((entries) => {
      const [e] = entries;
      if (!e) {
        return;
      }
      isVisible = e.isIntersecting;
      setCacheRetained(isVisible);
      onVisibility();
    });
    // A minimized window stops drawing but keeps its models, to be back at once.
    const onVisibility = () => stage?.setActive(isVisible && !document.hidden);
    document.addEventListener("visibilitychange", onVisibility);
    io.observe(viewport);
    return () => {
      ro.disconnect();
      io.disconnect();
      document.removeEventListener("visibilitychange", onVisibility);
      setCacheRetained(false);
    };
  });

  onDestroy(() => {
    seq++;
    run?.abort();
    setCacheRetained(false);
    stage?.dispose();
    stage = null;
  });

  function pickClip(name: string) {
    clip = name;
    stage?.setClip(name);
    time = 0;
  }

  function seek(t: number) {
    setModelPlaying(false);
    time = t;
    stage?.seek(t);
  }

  function onkey(e: KeyboardEvent) {
    if (e.key === "f" || e.key === "F") {
      e.preventDefault();
      stage?.frameAll();
    } else if (e.key === " " && duration > 0) {
      e.preventDefault();
      setModelPlaying(!prefs.modelPlaying);
    }
  }

  function dblclick(e: MouseEvent) {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    stage?.pick(e.clientX - r.left, e.clientY - r.top);
  }

  const shown = $derived((single && !sources) || chrome ? "textured" : prefs.modelShading);
  /** The change list gets a filter box past this many entries (a scene's hierarchy). */
  const FILTER_FROM = 8;
  /** Changes listed at first, and added by "Show more". */
  const CHANGES_STEP = 200;
  let changesShown = $state(CHANGES_STEP);
  const filtered = $derived(filter.trim() ? changes.filter((c) => c.name.toLowerCase().includes(filter.trim().toLowerCase())) : changes);
  const sym = { added: "+", removed: "−", modified: "~" } as const;
  const ready = $derived(!loading && !errors.after);
  const said = $derived.by<Fact[]>(() => {
    const now = counts.after;
    if (facts || chrome || !ready || !now) {
      return facts ?? [];
    }
    const grown = delta(counts.before?.triangles, now.triangles);
    return [
      { text: `${plural(now.meshes, "object")} · ${plural(now.triangles, "triangle")}`, title: countsText(now) },
      ...(grown ? [{ text: grown, changed: true }] : []),
    ];
  });
</script>

<ViewerFrame
  kind="model"
  label="3D preview of {path}"
  rows="minmax(0, 1fr){ready && clips.length > 0 ? ' auto' : ''}"
  facts={said}
  bind:expanded
  {onkey}
>
  {#snippet bar()}
    {@render lead?.()}
    <CompareModes
      bind:mode
      bind:onion
      enabled={!single}
      modes={merged ? [...FLAT_MODES, ["merged", "Merged"]] : FLAT_MODES}
      onionLabel="{before?.label} ghost"
      onionName="Ghost opacity"
      onionMin={0.1}
      onionMax={0.9}
    />
    {#if chrome}
      {@render chrome()}
    {:else if !errors.after}
      <Seg
        label="Shading"
        options={[
          { value: "textured", label: "Textured" },
          { value: "changes", label: "Changes", disabled: single && !sources },
        ]}
        value={shown}
        onpick={setModelShading}
      />
      <button
        type="button"
        class="tbtn solo"
        class:on={wire && !big}
        aria-pressed={wire && !big}
        disabled={big}
        title={big ? "Wireframe is off for models this large" : undefined}
        onclick={() => (wire = !wire)}>Wire</button
      >
      {#if shown === "changes"}
        <button
          type="button"
          class="tbtn solo"
          class:on={changedOnly}
          aria-pressed={changedOnly}
          title="Dim unchanged objects"
          onclick={() => (changedOnly = !changedOnly)}>Changed only</button
        >
      {/if}
    {/if}
    {#if ready && warnings > 0}
      <button
        type="button"
        class="warn-btn"
        class:on={notesOpen}
        aria-expanded={notesOpen}
        aria-label={plural(warnings, "warning")}
        title={notesOpen ? "Hide warnings" : "Show warnings"}
        onclick={() => (notesOpen = !notesOpen)}
        ><svg viewBox="0 0 16 16" width="13" height="13" aria-hidden="true"
          ><path d="M8 1.5 15 14H1z" fill="currentColor" /><path d="M8 6v4M8 11.6v.4" stroke="var(--panel)" stroke-width="1.6" stroke-linecap="round" /></svg
        >{warnings}</button
      >
    {/if}
  {/snippet}

  <div class="vp" bind:this={viewport}>
    <canvas bind:this={canvas} ondblclick={dblclick} aria-label="3D view; drag to orbit, right-drag to pan, wheel to zoom, F to frame"
    ></canvas>

    {#if !loading && !errors.after}
      {#if !single && mode === "side"}<div class="divider"></div>{/if}
      {#if !single && mode === "swipe"}
        <SwipeDivider value={split} onchange={(v) => (split = v)} host={() => viewport} margin={0.03} />
      {/if}
      {#if !single}
        {#if mode === "onion" || mode === "merged"}
          <div class="lbl both">
            <span class="on-picture cut ghost">ghost: {before?.label}</span>
            <span class="on-picture cut">{after.label}</span>
          </div>
        {:else}
          <span class="lbl on-picture" style:left="8px">{before?.label}</span>
          <span class="lbl on-picture" style:left={mode === "side" ? "calc(50% + 8px)" : undefined} style:right={mode === "swipe" ? "8px" : undefined}
            >{after.label}</span
          >
        {/if}
      {:else}
        <span class="lbl on-picture" style:left="8px">{after.label}</span>
      {/if}

      {#if shown === "changes" && changes.length > 0}
        <div class="legend" aria-label="Changes">
          {#if changes.length > FILTER_FROM}
            <input class="filter" type="search" placeholder="Filter {changes.length} changes" aria-label="Filter changes" bind:value={filter} />
          {/if}
          {#each filtered.slice(0, changesShown) as c, i (i)}
            <button type="button" title="Fly to {c.name}" onclick={() => stage?.frame(c.obj)}>
              <span class="dot" style:background={TINT[c.kind]}></span><b>{sym[c.kind]}</b>{c.name}<span class="why">{c.note}</span>
            </button>
          {/each}
          {#if filtered.length > changesShown}
            <button type="button" onclick={() => (changesShown += CHANGES_STEP)}>{(filtered.length - changesShown).toLocaleString("en-US")} more · Show more</button>
          {/if}
        </div>
      {/if}

      {#if warnings > 0 && notesOpen}
        <div class="notes" role="note">
          {#if errors.before}<span>{before?.label}: {errors.before}</span>{/if}
          {#each approx as s (s)}
            <span
              >{s} is shown as a standard lit material{#if (bases[s]?.slots.length ?? 0) > 1}
                <label class="base"
                  >· base map <select value={baseOf(s)} onchange={(e) => pickBase(s, e.currentTarget.value)}
                    >{#each bases[s].slots as p (p)}<option value={p}>{p}</option>{/each}</select
                  ></label
                >{/if}</span
            >
          {/each}
          {#each notes as n (n)}<span>{n}</span>{/each}
        </div>
      {/if}
    {/if}

    {#if filling && !errors.after}
      <p class="filling" aria-live="polite"><LoadingBar label={status.label} value={status.value} wide /></p>
    {/if}
    {#if loading}
      <p class="state loading"><LoadingBar label={status.label} value={status.value} wide /></p>
    {:else if lfsMissing && (meta || !onfetch)}
      <div class="state card"><LfsBinaryCard {path} {meta} {onfetch} /></div>
    {:else if errors.after}
      <ViewerError message={errors.after} {path} label={after.label} {onfetch} />
    {:else if lfsMissing && before && errors.before}
      <div class="state card"><SideError label={before.label} error={errors.before} {onfetch} /></div>
    {/if}
  </div>
  {#if ready && clips.length > 0}
    <Transport
      playing={prefs.modelPlaying}
      {time}
      span={duration}
      clock="{time.toFixed(2)} / {duration.toFixed(2)} s"
      position="Animation time"
      ontoggle={() => setModelPlaying(!prefs.modelPlaying)}
      onseek={seek}
    >
      {#snippet controls()}
        <select class="clip" aria-label="Clip" value={clip} onchange={(e) => pickClip(e.currentTarget.value)}>
          {#each clips as c, i (i)}<option value={c.name}>{c.name} · {c.duration.toFixed(1)} s</option>{/each}
        </select>
      {/snippet}
    </Transport>
  {/if}
</ViewerFrame>

<style>
  .vp {
    position: relative;
    min-height: 0;
    overflow: hidden;
    background: radial-gradient(120% 95% at 50% 30%, var(--panel), var(--bg));
  }
  canvas {
    display: block;
    width: 100%;
    height: 100%;
    touch-action: none;
  }
  .lbl {
    position: absolute;
    top: 8px;
  }
  .lbl.both {
    left: 8px;
    right: 8px;
    display: flex;
    gap: 6px;
    pointer-events: none;
  }
  .ghost {
    background: var(--l1);
    color: var(--on-l1);
  }
  .divider {
    position: absolute;
    inset: 0 auto 0 50%;
    width: 1px;
    background: var(--line);
    pointer-events: none;
  }
  .legend {
    position: absolute;
    top: 34px;
    left: 10px;
    display: grid;
    gap: 4px;
    justify-items: start;
    max-width: calc(50% - 20px);
    max-height: calc(100% - 44px);
    overflow-y: auto;
  }
  .legend .filter {
    width: 180px;
    font-size: 10.5px;
    padding: 2px 6px;
    border: 1px solid var(--line);
    border-radius: 5px;
    background: color-mix(in srgb, var(--panel) 92%, transparent);
    color: var(--fg);
  }
  .legend button {
    cursor: default;
    height: auto;
    color: inherit;
    font: inherit;
    display: flex;
    align-items: center;
    gap: 6px;
    max-width: 100%;
    padding: 2px 9px 2px 7px;
    border-radius: 999px;
    border: 1px solid var(--line);
    background: color-mix(in srgb, var(--panel) 88%, transparent);
    font-size: 11px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .legend button:hover,
  .legend button:focus-visible {
    border-color: var(--muted);
  }
  .dot {
    width: 8px;
    height: 8px;
  }
  .why {
    color: var(--muted);
    font: 10px var(--mono);
  }
  .warn-btn {
    border: 0;
    height: auto;
    flex: none;
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 2px 7px 2px 5px;
    border-radius: 999px;
    font: 600 10.5px var(--mono);
    color: var(--warn-ink);
    background: var(--warn);
    cursor: default;
  }
  .warn-btn:hover,
  .warn-btn:focus-visible,
  .warn-btn.on {
    outline: 1px solid var(--warn-ink);
  }
  .notes {
    position: absolute;
    z-index: 3;
    right: 8px;
    top: 8px;
    max-width: min(460px, calc(100% - 16px));
    max-height: calc(100% - 16px);
    overflow-y: auto;
    display: grid;
    align-content: start;
    gap: 2px;
    padding: 6px 10px;
    border-radius: 6px;
    background: var(--warn);
    color: var(--warn-ink);
    font-size: 11px;
  }
  .notes .base {
    margin-left: 4px;
    white-space: nowrap;
  }
  .notes select {
    margin-left: 3px;
    padding: 0 2px;
    font: 10.5px var(--mono);
    color: var(--fg);
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 3px;
  }
  .clip {
    max-width: 240px;
    font: 10.5px var(--mono);
  }
  .state {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
    margin: 0;
    color: var(--muted);
    font-size: 12px;
  }
  .filling {
    position: absolute;
    left: 10px;
    bottom: 8px;
    width: min(320px, calc(100% - 20px));
    margin: 0;
    padding: 4px 8px;
    border-radius: 4px;
    font-size: 11px;
    color: var(--muted);
    background: color-mix(in srgb, var(--panel) 80%, transparent);
    pointer-events: none;
  }
  .state.loading {
    background: color-mix(in srgb, var(--panel) 70%, transparent);
  }
  .state.card {
    background: var(--panel);
  }
</style>
