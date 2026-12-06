<script lang="ts">
  import { onMount, untrack } from "svelte";
  import { lfsFetchObject, type BinarySide, type FileDiff, type Hunk, type UnityYamlDiff } from "$lib/api";
  import { getRepoProgress } from "$lib/repo/activity";
  import { imageUrl, isImage } from "$lib/images";
  import type { ModelSide } from "$lib/model/open";
  import { prefs, viewModeFor } from "$lib/prefs.svelte";
  import { isUnityYaml } from "$lib/unity";
  import { viewerFor } from "$lib/viewers/route";
  import DiffView, { type LineAction } from "./DiffView.svelte";
  import FilePreview from "./FilePreview.svelte";
  import LoadingBar from "./LoadingBar.svelte";
  import UnityDiffView from "./UnityDiffView.svelte";

  const repoProgress = getRepoProgress();

  let {
    repoId,
    path,
    version,
    load,
    loadUnity,
    before = null,
    after = null,
    bust = 0,
    hunkActions = [],
    lineActions = [],
    focused = null,
    busy = false,
    hunks = $bindable([]),
    split = $bindable(false),
  }: {
    repoId: number;
    path: string;
    /** What besides `path` names the two versions (a commit, a stash, a side); a new one reloads. */
    version: string;
    /** The text diff, ignoring whitespace or not. */
    load: (ignoreWs: boolean) => Promise<FileDiff>;
    /** The structural diff of a Unity YAML file; the text diff shows when it fails. */
    loadUnity?: () => Promise<UnityYamlDiff>;
    /** The two versions, for the visual viewers and image diffs. */
    before?: ModelSide | null;
    after?: ModelSide | null;
    /** Bumped when the versions' content may have changed (a status read): reloads, keeping the old diff up meanwhile. */
    bust?: number;
    hunkActions?: { label: string; key?: string; run: (hunk: Hunk) => void }[];
    lineActions?: LineAction[];
    focused?: number | null;
    busy?: boolean;
    /** The text diff's hunks while the text diff is what shows, else none. */
    hunks?: Hunk[];
    /** Whether the text diff shows side by side: Settings' layout, Auto deciding by width. */
    split?: boolean;
  } = $props();

  let diff = $state.raw<FileDiff | null>(null);
  let unityDiff = $state.raw<UnityYamlDiff | null>(null);
  let error = $state<string | null>(null);
  /** Bumped after an LFS object arrives, so the versions load again. */
  let fetchRev = $state(0);
  let width = $state(0);
  let pane = $state<HTMLElement | null>(null);

  const TEXT_VISUAL_KINDS = new Set(["scene", "material", "curves", "table"]);
  const mode = $derived(viewModeFor(path));
  const viewerKind = $derived(viewerFor(path));
  const showVisual = $derived(mode === "visual" && viewerKind !== null && !!after);
  const skipTextDiff = $derived(showVisual && viewerKind !== null && TEXT_VISUAL_KINDS.has(viewerKind));
  const structural = $derived(isUnityYaml(path) && mode === "structure" && !!loadUnity);
  const versionBust = $derived(bust + fetchRev);
  const images = $derived(
    before && after && isImage(path)
      ? {
          before: { label: before.label, url: imageUrl(repoId, path, before.at, versionBust) },
          after: { label: after.label, url: imageUrl(repoId, path, after.at, versionBust) },
        }
      : null,
  );

  const EMPTY_HUNKS: Hunk[] = [];
  const nextHunks = $derived(!showVisual && !(structural && unityDiff) && diff ? diff.hunks : EMPTY_HUNKS);
  const nextSplit = $derived(prefs.diffLayout === "auto" ? width >= 1400 : prefs.split);

  $effect(() => {
    hunks = nextHunks;
  });

  $effect(() => {
    split = nextSplit;
  });

  onMount(() => {
    if (!pane) {
      return;
    }
    width = pane.clientWidth;
    const ro = new ResizeObserver((entries) => (width = entries[0].contentRect.width));
    ro.observe(pane);
    return () => ro.disconnect();
  });

  // A new file, version or setting clears the diff so loading shows; a bust alone keeps it up.
  let shownView = "";

  $effect(() => {
    const ws = prefs.ignoreWhitespace;
    const wantUnity = structural;
    const view = `${repoId}\n${path}\n${version}\n${ws}\n${wantUnity}`;
    void versionBust;
    if (view !== shownView) {
      shownView = view;
      diff = null;
      unityDiff = null;
    }
    error = null;
    if (skipTextDiff) {
      return;
    }
    let stale = false;
    const loadText = () =>
      untrack(() => load(ws)).then(
        (d) => {
          if (!stale) {
            diff = d;
            unityDiff = null;
          }
        },
        (err) => {
          if (!stale) {
            error = String(err);
          }
        },
      );
    if (wantUnity && loadUnity) {
      untrack(() => loadUnity()).then(
        (u) => {
          if (!stale) {
            unityDiff = u;
          }
        },
        () => {
          if (!stale) {
            loadText();
          }
        },
      );
    } else {
      loadText();
    }
    return () => {
      stale = true;
    };
  });

  async function fetchLfs(_side: "before" | "after", meta: BinarySide) {
    if (!meta.oid) {
      return;
    }
    const { runLfs } = repoProgress;
    if (runLfs) {
      await runLfs(async (id) => ({
        value: await lfsFetchObject(id, meta.oid!, meta.size, path),
        notice: null,
      }));
    } else {
      await lfsFetchObject(repoId, meta.oid, meta.size, path);
    }
    fetchRev += 1;
  }
</script>

<div class="pane" bind:this={pane}>
  {#if showVisual && after}
    <FilePreview {repoId} {path} {before} {after} bust={versionBust} meta={diff?.binaryMeta ?? null} onfetch={fetchLfs} />
  {:else if error}
    <p role="alert" class="note">{error}</p>
  {:else if structural && unityDiff}
    <UnityDiffView diff={unityDiff} />
  {:else if diff}
    <DiffView {diff} {busy} {hunkActions} {lineActions} {focused} {images} {split} onfetchlfs={fetchLfs} />
  {:else}
    <p class="note"><LoadingBar label={structural ? "Loading structural diff…" : "Loading diff…"} /></p>
  {/if}
</div>

<style>
  .pane {
    display: flex;
    flex-direction: column;
    flex: 1;
    min-height: 0;
    min-width: 0;
  }
  .note {
    margin: 12px 10px;
    font-size: 11.5px;
  }
</style>
