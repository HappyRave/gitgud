<script lang="ts">
  import { onMount, untrack } from "svelte";
  import { fileStamp, lfsFetchObject, type BinarySide, type FileDiff, type Hunk, type UnityYamlDiff } from "$lib/api";
  import { getRepoTab } from "$lib/repo/context";
  import { getRepoProgress } from "$lib/repo/activity";
  import { imageUrl, isImage } from "$lib/images";
  import type { FetchSide } from "$lib/lfsFetch.svelte";
  import type { ModelSide } from "$lib/model/open";
  import { prefs, viewModeFor } from "$lib/prefs.svelte";
  import { sameData } from "$lib/util";
  import { isUnityYaml } from "$lib/unity";
  import { viewerFor } from "$lib/viewers/route";
  import DiffView, { type HunkAction, type LineAction } from "./DiffView.svelte";
  import FilePreview from "$lib/components/viewers/FilePreview.svelte";
  import LoadingBar from "$lib/components/chrome/LoadingBar.svelte";
  import UnityDiffView from "./UnityDiffView.svelte";

  const tab = getRepoTab();
  const repoProgress = getRepoProgress();

  let {
    repoId,
    path,
    version,
    load,
    loadUnity,
    before = null,
    after = null,
    bust = null,
    hunkActions = [],
    lineActions = [],
    focused = null,
    busy = false,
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
    /** The working copy's revision, bumped on every status read: reloads, keeping the old diff up meanwhile. */
    bust?: number | null;
    hunkActions?: HunkAction[];
    lineActions?: LineAction[];
    focused?: number | null;
    busy?: boolean;
  } = $props();

  let diff = $state.raw<FileDiff | null>(null);
  let unityDiff = $state.raw<UnityYamlDiff | null>(null);
  let error = $state<string | null>(null);
  /** Why the text diff stands in for the structural one. */
  let structureError = $state<string | null>(null);
  /** Bumped after an LFS object arrives, so the versions load again. */
  let fetchRev = $state(0);
  let width = $state(0);
  let pane = $state<HTMLElement | null>(null);

  const tabActive = $derived(tab.getActive ? tab.getActive() : true);
  const TEXT_VISUAL_KINDS = new Set(["scene", "material", "curves", "table"]);
  const mode = $derived(viewModeFor(path));
  const viewerKind = $derived(viewerFor(path));
  const showVisual = $derived(mode === "visual" && viewerKind !== null && !!after);
  const skipTextDiff = $derived(showVisual && viewerKind !== null && (TEXT_VISUAL_KINDS.has(viewerKind) || isUnityYaml(path)));
  const structural = $derived(isUnityYaml(path) && mode === "structure" && !!loadUnity);
  /** Bumped when what the pane shows moved, which a status read alone doesn't tell. */
  let moved = $state(0);
  let kept = { view: "", moved: 0, rev: 0 };
  /**
   * The revision the pane loads: held through status reads that didn't touch this file, which
   * must not reload its diff, rewind a sound or reset a camera.
   */
  const contentRev = $derived.by(() => {
    const view = `${repoId}\n${path}\n${version}`;
    if (view !== kept.view || moved !== kept.moved) {
      kept = { view, moved, rev: untrack(() => bust ?? 0) };
    }
    return kept.rev;
  });
  const viewerBust = $derived(contentRev + fetchRev);
  const images = $derived(
    before && after && isImage(path)
      ? {
          before: { label: before.label, url: imageUrl(repoId, path, before.at, viewerBust) },
          after: { label: after.label, url: imageUrl(repoId, path, after.at, viewerBust) },
        }
      : null,
  );

  let stamped: { view: string; stamp: string } | null = null;
  $effect(() => {
    if (bust === null) {
      return;
    }
    const view = `${repoId}\n${path}`;
    let stale = false;
    fileStamp(repoId, path).then(
      (stamp) => {
        if (stale) {
          return;
        }
        if (stamped?.view === view && stamped.stamp !== stamp) {
          moved += 1;
        }
        stamped = { view, stamp };
      },
      (err) => {
        // Not knowing, show it anew.
        if (!stale) {
          console.error("file stamp:", err);
          moved += 1;
        }
      },
    );
    return () => {
      stale = true;
    };
  });

  const EMPTY_HUNKS: Hunk[] = [];
  const text = $derived(!showVisual && !(structural && unityDiff) && !!diff && !diff.binary);
  const hunks = $derived(text && diff ? diff.hunks : EMPTY_HUNKS);
  const split = $derived(prefs.diffLayout === "auto" ? width >= 1400 : prefs.split);

  /** The text diff's hunks while the text diff is what shows, else none. */
  export function getHunks(): Hunk[] {
    return hunks;
  }
  /** Whether the text diff shows side by side: Settings' layout, Auto deciding by width. */
  export function isSplit(): boolean {
    return split;
  }
  /** Whether the text diff is what shows. */
  export function isText(): boolean {
    return text;
  }

  onMount(() => {
    if (!pane) {
      return;
    }
    width = pane.clientWidth;
    const ro = new ResizeObserver((entries) => {
      const w = entries[0]?.contentRect.width ?? 0;
      if (w > 0) {
        width = w;
      }
    });
    ro.observe(pane);
    return () => ro.disconnect();
  });

  // A new file, version or setting clears the diff so loading shows; a bust alone keeps it up.
  let shownView = "";
  // A string, so a parent's new `opened` object with the same id doesn't rerun the load.
  const loadView = $derived(`${repoId}\n${path}\n${version}\n${prefs.ignoreWhitespace}\n${structural}`);

  $effect(() => {
    const view = loadView;
    const ws = prefs.ignoreWhitespace;
    const wantUnity = structural;
    void viewerBust;
    if (view !== shownView) {
      shownView = view;
      diff = null;
      unityDiff = null;
      structureError = null;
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
            // The same content keeps its object, so picked lines and open cards survive a status read.
            if (!sameData(d, diff)) {
              diff = d;
            }
            unityDiff = null;
          }
        },
        (err) => {
          if (!stale) {
            error = String(err);
          }
        },
      );
    const loadStructure = untrack(() => (wantUnity ? loadUnity : undefined));
    if (loadStructure) {
      untrack(() => loadStructure()).then(
        (u) => {
          if (stale) {
            return;
          }
          structureError = null;
          if (!sameData(u, unityDiff)) {
            unityDiff = u;
          }
        },
        (err) => {
          if (!stale) {
            structureError = String(err);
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

  async function fetchLfs(side: FetchSide, known: BinarySide | null) {
    // The visual view skips the text diff, which is what names the LFS object.
    const meta = known ?? (await load(prefs.ignoreWhitespace)).binaryMeta?.[side];
    const oid = meta?.oid;
    if (!meta || !oid) {
      throw new Error(`${path} has no LFS object to fetch`);
    }
    const { runLfs } = repoProgress;
    if (runLfs) {
      await runLfs(async (id) => ({
        value: await lfsFetchObject(id, oid, meta.size, path),
        notice: null,
      }));
    } else {
      await lfsFetchObject(repoId, oid, meta.size, path);
    }
    fetchRev += 1;
  }
</script>

<div class="pane" bind:this={pane}>
  {#if showVisual && after}
    {#if tabActive}
      <FilePreview {repoId} {path} {before} {after} bust={viewerBust} meta={diff?.binaryMeta ?? null} onfetch={fetchLfs} />
    {/if}
  {:else if error}
    <p role="alert" class="note">{error}</p>
  {:else if structural && unityDiff}
    <UnityDiffView diff={unityDiff} />
  {:else if diff}
    {#if structureError}
      <p class="note why" title={structureError}>Structure can't be shown: {structureError}</p>
    {/if}
    <DiffView {diff} {busy} {hunkActions} {lineActions} {focused} {images} {split} active={tabActive} onfetchlfs={fetchLfs} />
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
  .why {
    flex: none;
    margin: 4px 10px;
    color: var(--warn-ink);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
</style>
