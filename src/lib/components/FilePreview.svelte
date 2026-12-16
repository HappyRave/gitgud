<script lang="ts">
  import { untrack } from "svelte";
  import { type BinaryMeta, type BinarySide, type UnityAssetInfo, unityAssetInfo } from "$lib/api";
  import { type Failure, failure } from "$lib/failure";
  import type { ModelSide } from "$lib/model/open";
  import { toVersion } from "$lib/model/source";
  import { warmScene } from "$lib/model/warm";
  import { formatBytes, plural } from "$lib/text";
  import { prefs, setViewMode } from "$lib/prefs.svelte";
  import { metaTarget, type ViewerKind, viewerFor } from "$lib/viewers/route";
  import AudioViewer from "./AudioViewer.svelte";
  import CurveViewer from "./CurveViewer.svelte";
  import DataViewer from "./DataViewer.svelte";
  import FontViewer from "./FontViewer.svelte";
  import LoadingBar from "./LoadingBar.svelte";
  import MaterialViewer from "./MaterialViewer.svelte";
  import PdfViewer from "./PdfViewer.svelte";
  import ModelViewer from "./ModelViewer.svelte";
  import PreviewCard from "./PreviewCard.svelte";
  import SideError from "./SideError.svelte";
  import SpriteViewer from "./SpriteViewer.svelte";
  import VideoViewer from "./VideoViewer.svelte";

  let {
    repoId,
    path,
    before,
    after,
    bust = 0,
    meta = null,
    onfetch,
  }: {
    repoId: number;
    path: string;
    /** The earlier version, or null for a new file. */
    before: ModelSide | null;
    after: ModelSide;
    bust?: number;
    meta?: BinaryMeta | null;
    onfetch?: (side: "before" | "after", meta: BinarySide) => Promise<void>;
  } = $props();

  // The viewers load when the versions they're given change; a parent building them anew
  // each render (SidePick) passes equal objects, which mustn't reload the file.
  function keepEqual<T>() {
    let kept: { key: string; value: T } | null = null;
    return (value: T): T => {
      const key = JSON.stringify(value);
      if (kept?.key !== key) {
        kept = { key, value };
      }
      return kept.value;
    };
  }
  const sameBefore = keepEqual<ModelSide | null>();
  const sameAfter = keepEqual<ModelSide>();
  const shownBefore = $derived(sameBefore(before));
  const shownAfter = $derived(sameAfter(after));

  /** Unity class ids with a visual view: 43 Mesh opens in 3D, 114 ScriptableObject as a grid. */
  const ASSET_VIEWS: Record<number, ViewerKind> = { 43: "model", 114: "table" };

  const target = $derived(metaTarget(path) ?? path);
  const kind = $derived(viewerFor(path));
  /** Unity text formats whose contents decide the view, or that may be stored binary. */
  const isPrefab = $derived(/\.prefab$/i.test(target));
  const probes = $derived(kind === "asset" || kind === "material" || kind === "curves" || kind === "scene" || isPrefab);

  let probed = $state<{ key: string; before: UnityAssetInfo | null; after: UnityAssetInfo | null } | null>(null);
  let probeError = $state.raw<Failure | null>(null);

  // A string, so a parent passing equal versions as new objects doesn't re-probe (and remount the viewer).
  const probeKey = $derived(`${repoId}:${target}:${JSON.stringify(before)}:${JSON.stringify(after)}:${bust}`);
  // Keyed, so the previous file's result never decides this file's view, not even for one frame.
  const info = $derived(probed?.key === probeKey ? probed : null);

  $effect(() => {
    const key = probeKey;
    probeError = null;
    if (!probes) {
      return;
    }
    untrack(() => {
      const read = (side: ModelSide) => unityAssetInfo(repoId, side.path ?? target, toVersion(side.at));
      // The earlier version may be unreadable (an LFS object not here): the view still
      // opens on the shown one, whose failure is reported.
      Promise.all([before ? read(before).catch(() => null) : null, read(after)]).then(
        ([b, a]) => {
          if (key === probeKey) {
            probed = { key, before: b, after: a };
          }
        },
        (err) => {
          if (key === probeKey) {
            probeError = failure(err);
          }
        },
      );
    });
  });

  const binary = $derived(!!info && (info.before?.binary || info.after?.binary));
  /** Scenes and prefabs above Settings › Previews' object limit open on a card first. */
  let openAnyway = $state(false);
  const objects = $derived(Math.max(info?.before?.objects ?? 0, info?.after?.objects ?? 0));
  const heavy = $derived((kind === "scene" || isPrefab) && objects > prefs.auto3dLimit && !openAnyway);
  $effect(() => {
    void target;
    openAnyway = false;
  });
  const shown = $derived(kind === "asset" ? (info ? ASSET_VIEWS[info.after?.classId ?? info.before?.classId ?? 0] ?? null : "probing") : kind);
  const sizes = $derived(
    info ? [info.before?.size, info.after?.size].filter((s): s is number => s != null).map(formatBytes).join(" → ") : "",
  );
  const openSides = $derived([...(before ? [before] : []), after]);

  // While the card waits for a click, the scene gets ready (its info, then its textures).
  $effect(() => {
    void probeKey;
    if (heavy && !binary) {
      const id = repoId;
      const t = target;
      const sides = openSides;
      const b = bust;
      const timer = setTimeout(() => warmScene(id, t, sides, b), 180);
      return () => clearTimeout(timer);
    }
  });
</script>

<div class="preview">
  {#if metaTarget(path)}
    <p class="note" role="note">
      <b>Import settings changed</b> in <code>{path.slice(path.lastIndexOf("/") + 1)}</code>; the asset is shown at both
      versions with each version's settings.
    </p>
  {/if}
  {#if probeError}
    <SideError label={after.label} error={probeError} which="after" meta={metaTarget(path) ? null : meta?.after} {onfetch} />
  {:else if probes && !info}
    <p class="loading"><LoadingBar label="Reading the file…" /></p>
  {:else if binary}
    <PreviewCard
      {repoId}
      path={target}
      title="Stored in Unity's binary format"
      lines={[
        "Asset Serialization isn't Force Text for this file, so its contents can't be read or compared. Settings › Unity Setup checks the project's serialization.",
        `Size ${sizes}`,
      ]}
      sides={openSides}
    />
  {:else if heavy}
    <div class="none">
      <p>
        <b>{plural(objects, "object")}.</b> 3D opens by itself up to {prefs.auto3dLimit.toLocaleString("en-US")}
        (Settings › Previews), so this one opens on request.
      </p>
      <span class="actions">
        <button type="button" onclick={() => (openAnyway = true)}>Open in 3D</button>
        <button type="button" onclick={() => setViewMode(path, "structure")}>Show Structure</button>
      </span>
    </div>
  {:else if shown === "scene"}
    <ModelViewer {repoId} path={target} before={shownBefore} after={shownAfter} {bust} {meta} {onfetch} merged />
  {:else if shown === "model"}
    <ModelViewer {repoId} path={target} before={shownBefore} after={shownAfter} {bust} {meta} {onfetch} />
  {:else if shown === "material"}
    <MaterialViewer {repoId} path={target} before={shownBefore} after={shownAfter} {bust} {meta} {onfetch} />
  {:else if shown === "curves"}
    <CurveViewer {repoId} path={target} before={shownBefore} after={shownAfter} {bust} />
  {:else if shown === "atlas"}
    <SpriteViewer {repoId} path={target} before={shownBefore} after={shownAfter} {bust} {meta} {onfetch} />
  {:else if shown === "video"}
    <VideoViewer {repoId} path={target} before={shownBefore} after={shownAfter} {bust} {meta} {onfetch} />
  {:else if shown === "pdf"}
    <PdfViewer {repoId} path={target} before={shownBefore} after={shownAfter} {bust} {meta} {onfetch} />
  {:else if shown === "table"}
    <DataViewer {repoId} path={target} before={shownBefore} after={shownAfter} {bust} />
  {:else if shown === "audio"}
    <AudioViewer {repoId} path={target} before={shownBefore} after={shownAfter} {bust} {meta} {onfetch} />
  {:else if shown === "font"}
    <FontViewer {repoId} path={target} before={shownBefore} after={shownAfter} {bust} {meta} {onfetch} />
  {:else}
    <div class="none">
      <p>No visual view for this kind of asset.</p>
      <button type="button" onclick={() => setViewMode(path, "structure")}>Show Structure</button>
    </div>
  {/if}
</div>

<style>
  .preview {
    display: flex;
    flex-direction: column;
    min-height: 0;
    flex: 1;
  }
  .preview > :global(:last-child) {
    flex: 1;
    min-height: 0;
  }
  .note {
    margin: 6px 10px 0;
    padding: 5px 9px;
    border-radius: 5px;
    background: var(--warn);
    color: var(--warn-ink);
    font-size: 11.5px;
  }
  .note code {
    font: 11px var(--mono);
  }
  .loading {
    margin: 12px 10px;
    font-size: 11.5px;
  }
  .none {
    display: grid;
    justify-items: start;
    gap: 8px;
    padding: 14px 12px;
    color: var(--muted);
    font-size: 12px;
  }
  .none p {
    margin: 0;
  }
  .actions {
    display: flex;
    gap: 6px;
  }
</style>
