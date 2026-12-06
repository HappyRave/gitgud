<script lang="ts">
  import {
    conflictSides,
    lfsFetchObject,
    propertyMergeOffer,
    type ConflictSides,
    type LfsLock,
    type MergeOffer,
    type MergeSide,
    type SideInfo,
  } from "$lib/api";
  import { inTextField } from "$lib/keys";
  import { formatSizeDelta, imageFormatLabel, imageUrl, isImage } from "$lib/images";
  import { sideKey } from "$lib/keys";
  import { formatSize } from "$lib/merge/resolve";
  import { viewerFor } from "$lib/viewers/route";
  import { getRepoProgress } from "$lib/repo/activity";
  import FilePreview from "./FilePreview.svelte";
  import LockIcon from "./LockIcon.svelte";
  import ImageDiff from "./ImageDiff.svelte";

  let {
    repoId,
    path,
    revision,
    yoursLabel,
    theirsLabel,
    busy = false,
    suspended = false,
    lock = null,
    onpick,
    onmergebyproperty,
  }: {
    repoId: number;
    path: string;
    revision: number;
    yoursLabel: string;
    theirsLabel: string;
    busy?: boolean;
    suspended?: boolean;
    lock?: LfsLock | null;
    onpick: (side: MergeSide) => void;
    /** Unity YAML: offered when all three versions can be merged by property (R9). */
    onmergebyproperty?: () => void;
  } = $props();

  let offer = $state<MergeOffer | null>(null);
  let offerError = $state<string | null>(null);
  let fetchingOffer = $state(false);

  function loadOffer() {
    const key = `${repoId}:${path}:${revision}`;
    offerError = null;
    propertyMergeOffer(repoId, path).then(
      (o) => {
        if (key === `${repoId}:${path}:${revision}`) {
          offer = o;
        }
      },
      (err) => {
        if (key === `${repoId}:${path}:${revision}`) {
          offerError = String(err);
        }
      },
    );
  }

  $effect(() => {
    offer = null;
    if (onmergebyproperty) {
      loadOffer();
    }
  });

  const repoProgress = getRepoProgress();

  async function fetchForMerge(missing: { oid: string; size: number }[]) {
    if (fetchingOffer) {
      return;
    }
    const key = `${repoId}:${path}:${revision}`;
    const currentRepo = repoId;
    const currentPath = path;
    fetchingOffer = true;
    offerError = null;
    try {
      if (repoProgress.runLfs) {
        await repoProgress.runLfs(async (id) => {
          for (const m of missing) {
            await lfsFetchObject(id, m.oid, m.size, currentPath);
          }
          return { value: null, notice: null };
        });
      } else {
        for (const m of missing) {
          await lfsFetchObject(currentRepo, m.oid, m.size, currentPath);
        }
      }
      if (key !== `${repoId}:${path}:${revision}`) {
        return;
      }
      fetchRev += 1;
      const nextSides = await conflictSides(currentRepo, currentPath);
      if (key === `${repoId}:${path}:${revision}`) {
        sides = nextSides;
        loadOffer();
      }
    } catch (err) {
      if (key === `${repoId}:${path}:${revision}`) {
        offerError = String(err);
      }
    } finally {
      if (key === `${repoId}:${path}:${revision}`) {
        fetchingOffer = false;
      }
    }
  }

  const plural = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;

  let sides = $state<ConflictSides | null>(null);
  let error = $state<string | null>(null);
  let fetchRev = $state(0);
  let fetching = $state<{ yours: boolean; theirs: boolean }>({ yours: false, theirs: false });
  let fetchError = $state<{ yours: string | null; theirs: string | null }>({ yours: null, theirs: null });
  let loadedFileKey = "";

  $effect(() => {
    const key = `${repoId}:${path}:${revision}`;
    const fileKey = `${repoId}:${path}`;
    if (fileKey !== loadedFileKey) {
      loadedFileKey = fileKey;
      sides = null;
      error = null;
      offer = null;
      offerError = null;
      fetchingOffer = false;
    }
    fetchRev = 0;
    fetching = { yours: false, theirs: false };
    fetchError = { yours: null, theirs: null };
    repoProgress.activity("Loading conflict…", () => conflictSides(repoId, path)).then(
      (s) => {
        if (key === `${repoId}:${path}:${revision}`) {
          sides = s;
          error = null;
        }
      },
      (err) => {
        if (key === `${repoId}:${path}:${revision}`) {
          error = String(err);
        }
      },
    );
  });

  const deletion = $derived(!!sides && (!sides.yours || !sides.theirs));
  const anyLfs = $derived(Boolean(sides?.yours?.lfs || sides?.theirs?.lfs));
  const fmtLabel = $derived(imageFormatLabel(path));
  const conflictKindLabel = $derived(deletion ? "deleted on one side" : anyLfs ? "LFS binary" : "binary");
  const theirsDelta = $derived(formatSizeDelta(sides?.yours?.size, sides?.theirs?.size));

  function onKeydown(event: KeyboardEvent) {
    if (suspended) {
      return;
    }
    if (
      (event.key === "m" || event.key === "M") &&
      offer?.kind === "ready" &&
      onmergebyproperty &&
      !busy &&
      !event.ctrlKey &&
      !event.altKey &&
      !event.metaKey &&
      !inTextField(event.target)
    ) {
      event.preventDefault();
      onmergebyproperty();
      return;
    }
    const side = sideKey(event);
    if (side && sides && !busy) {
      event.preventDefault();
      onpick(side);
    }
  }

  async function fetchSide(info: Pick<SideInfo, "size" | "oid">) {
    if (!info.oid) {
      return;
    }
    const oid = info.oid;
    const key = `${repoId}:${path}:${revision}`;
    const currentRepo = repoId;
    const currentPath = path;
    if (repoProgress.runLfs) {
      await repoProgress.runLfs(async (id) => ({
        value: await lfsFetchObject(id, oid, info.size, currentPath),
        notice: null,
      }));
    } else {
      await lfsFetchObject(currentRepo, oid, info.size, currentPath);
    }
    if (key !== `${repoId}:${path}:${revision}`) {
      return;
    }
    fetchRev += 1;
    const nextSides = await conflictSides(currentRepo, currentPath);
    if (key === `${repoId}:${path}:${revision}`) {
      sides = nextSides;
      if (onmergebyproperty) {
        loadOffer();
      }
    }
  }

  async function runInlineFetch(side: MergeSide, info: SideInfo) {
    if (fetching[side] || busy) {
      return;
    }
    const key = `${repoId}:${path}:${revision}`;
    fetching = { ...fetching, [side]: true };
    fetchError = { ...fetchError, [side]: null };
    try {
      await fetchSide(info);
    } catch (err) {
      if (key === `${repoId}:${path}:${revision}`) {
        fetchError = { ...fetchError, [side]: String(err) };
      }
    } finally {
      if (key === `${repoId}:${path}:${revision}`) {
        fetching = { ...fetching, [side]: false };
      }
    }
  }
</script>

<svelte:window onkeydown={onKeydown} />

<section class="pick" aria-label="Pick a side for {path}">
  <div class="ph">
    <span class="name">{path}</span>
    {#if fmtLabel}
      <span class="tag">{fmtLabel}</span>
    {/if}
    <span class="ct">· {conflictKindLabel} · can't be merged, pick a side</span>
    {#if lock}
      <span class="lockpill" class:theirs={!lock.ours} title="Locked by {lock.owner} since {lock.lockedAt}">
        <LockIcon size={10} /> {lock.ours ? "Locked by you" : `Locked by ${lock.owner}`}
      </span>
    {/if}
  </div>
  {#if onmergebyproperty}
    <div class="offer" aria-label="Merge by property">
      {#if offerError}
        <span class="ferr" role="alert">{offerError}</span>
      {:else if !offer}
        <span class="muted">Reading both versions to see if they can be merged by property…</span>
      {:else if offer.kind === "ready"}
        <b>Both versions are Unity text YAML: they can be merged property by property.</b>
        <span class="counts">
          <span class="chip yours">{offer.yours} only {yoursLabel}</span>
          <span class="chip theirs">{offer.theirs} only {theirsLabel}</span>
          <span class="chip clash">{plural(offer.clashes, "clash", "clashes")}</span>
          {#if offer.objects > 0}<span class="chip">{plural(offer.objects, "object")} added or deleted</span>{/if}
        </span>
        <span class="acts">
          <button type="button" class="pri" disabled={busy} onclick={onmergebyproperty}>
            Merge by property… <span class="k">M</span>
          </button>
          <span class="muted">Opens the review. Nothing is written until you save.</span>
        </span>
      {:else if offer.kind === "needsFetch"}
        {@const total = offer.missing.reduce((n, m) => n + m.size, 0)}
        <b>Merge by property needs {offer.missing.map((m) => (m.side === "base" ? "the common version" : m.side === "yours" ? yoursLabel : theirsLabel)).join(" and ")}, not downloaded from LFS yet.</b>
        <span class="acts">
          <button type="button" class="pri" disabled={busy || fetchingOffer} onclick={() => offer?.kind === "needsFetch" && fetchForMerge(offer.missing)}>
            {fetchingOffer ? "Fetching…" : `Fetch ${offer.missing.length === 1 ? "it" : "them"} (${formatSize(total)})`}
          </button>
          <span class="muted">Then gitgud counts the changes.</span>
        </span>
      {:else}
        <span class="muted">Can't merge by property: {offer.reason}.</span>
      {/if}
    </div>
  {/if}
  {#if error}
    <p role="alert" class="pad">{error}</p>
  {:else if sides}
    {#if isImage(path) && (sides.yours || sides.theirs)}
      <div class="viewer">
        <ImageDiff
          {path}
          before={{ label: `Yours · ${yoursLabel}`, url: imageUrl(repoId, path, { at: "yours" }, revision + fetchRev) }}
          after={{ label: `Theirs · ${theirsLabel}`, url: imageUrl(repoId, path, { at: "theirs" }, revision + fetchRev) }}
          beforeMeta={sides.yours}
          afterMeta={sides.theirs}
          onfetch={(_, meta) => fetchSide(meta)}
        />
      </div>
    {:else if viewerFor(path) && (sides.yours || sides.theirs)}
      <!-- One side deleted the file: the other is shown alone. -->
      {@const both = sides.yours != null && sides.theirs != null}
      {@const yours = { label: `Yours · ${yoursLabel}`, at: { at: "yours" as const } }}
      <div class="viewer model">
        <FilePreview
          {repoId}
          {path}
          before={both ? yours : null}
          after={sides.theirs ? { label: `Theirs · ${theirsLabel}`, at: { at: "theirs" as const } } : yours}
          bust={revision + fetchRev}
          meta={{ before: both ? sides.yours : null, after: sides.theirs ?? sides.yours }}
          onfetch={(_, meta) => fetchSide(meta)}
        />
      </div>
    {/if}
    <div class="cards">
      {#each [{ side: "yours" as const, label: `Yours · ${yoursLabel}`, info: sides.yours, key: "1", delta: null }, { side: "theirs" as const, label: `Theirs · ${theirsLabel}`, info: sides.theirs, key: "2", delta: theirsDelta }] as card (card.side)}
        <div class="cd {card.side}">
          <b>{card.label}</b>
          {#if card.info}
            {@const info = card.info}
            <span class="what">
              <span>{formatSize(info.size)}</span>
              {#if card.delta}
                <span class="delta">{card.delta}</span>
              {/if}
              {#if info.lfs}
                {@const hydrated = info.hydrated !== false}
                <span class="badge lfs">LFS</span>
                <span class="pill" class:ok={hydrated} class:ptr={!hydrated}>
                  {hydrated ? "Hydrated" : "Pointer only"}
                </span>
              {/if}
            </span>
            {#if info.oid}
              <span class="oid mono" title="sha256:{info.oid}">OID {info.oid.slice(0, 12)}</span>
            {/if}
            {#if info.lfs && info.hydrated === false && info.oid}
              <button
                type="button"
                class="fetchbtn"
                disabled={busy || fetching[card.side]}
                onclick={() => runInlineFetch(card.side, info)}
              >
                {fetching[card.side] ? "Fetching…" : `Fetch LFS object (${formatSize(info.size)})`}
              </button>
              {#if fetchError[card.side]}
                <span class="ferr" role="alert">{fetchError[card.side]}</span>
              {/if}
            {/if}
          {:else}
            <span class="what gone">Deleted on this side</span>
          {/if}
          <button disabled={busy} onclick={() => onpick(card.side)}>
            <span class="k">{card.key}</span>
            {card.info ? "Keep this one" : "Keep it deleted"}
          </button>
        </div>
      {/each}
    </div>
    <p class="ab pad">
      {deletion
        ? "One branch deleted the file while the other changed it: keep the changed file or the deletion."
        : "Binary files can't be merged line by line. The side you keep is staged; Ctrl+Z undoes the pick."}
    </p>
  {/if}
</section>

<style>
  .offer {
    display: grid;
    gap: 6px;
    margin: 10px 10px 0;
    padding: 10px 12px;
    border: 1px solid var(--line);
    border-radius: 6px;
    background: var(--panel);
    font-size: 12px;
    flex: none;
  }
  .offer .counts,
  .offer .acts {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
  }
  .offer .muted {
    color: var(--muted);
  }
  .chip {
    font: 600 10px var(--mono);
    padding: 1px 7px;
    border-radius: 9px;
    background: var(--hover);
    color: var(--muted);
  }
  .chip.yours {
    background: var(--yours-bg);
    color: var(--yours);
  }
  .chip.theirs {
    background: var(--theirs-bg);
    color: var(--theirs);
  }
  .chip.clash {
    background: var(--bad);
    color: var(--bad-ink);
  }
  .pick {
    display: flex;
    flex-direction: column;
    height: 100%;
    overflow-y: auto;
    background: var(--panel);
  }
  .name {
    text-transform: none;
    letter-spacing: 0;
    color: var(--fg);
  }
  .tag {
    font: 700 10px var(--mono);
    padding: 1px 5px;
    border-radius: 3px;
    background: var(--hover);
    color: var(--fg);
  }
  .lockpill {
    margin-left: auto;
    font: 600 11px var(--body);
    padding: 1px 7px;
    border-radius: 999px;
    background: var(--sel);
    color: var(--l0);
  }
  .lockpill.theirs {
    background: var(--warn);
    color: var(--warn-ink);
  }
  .viewer {
    border-bottom: 1px solid var(--line);
    background: var(--bg);
  }
  .viewer.model {
    height: 460px;
  }
  .pad {
    padding: 0 16px 14px;
    margin: 0;
  }
  .cards {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 320px));
    gap: 16px;
    padding: 16px;
  }
  .cd {
    display: grid;
    gap: 8px;
    justify-items: start;
    padding: 14px;
    border: 1px solid var(--line);
    border-radius: 8px;
  }
  .cd.yours b {
    color: var(--yours);
  }
  .cd.theirs b {
    color: var(--theirs);
  }
  .what {
    display: flex;
    gap: 6px;
    align-items: center;
    flex-wrap: wrap;
    font: 600 18px var(--mono);
  }
  .what.gone {
    font: italic 13px var(--body);
    color: var(--muted);
  }
  .delta {
    font: 600 11px var(--mono);
    color: var(--muted);
  }
  .badge.lfs {
    font: 700 10px var(--mono);
    padding: 1px 5px;
    border-radius: 3px;
    background: var(--sel);
    color: var(--l0);
  }
  .pill {
    font: 600 10px var(--mono);
    padding: 1px 6px;
    border-radius: 999px;
    background: var(--hover);
    color: var(--muted);
  }
  .pill.ok {
    background: var(--add);
    color: var(--add-ink);
  }
  .pill.ptr {
    background: var(--warn);
    color: var(--warn-ink);
  }
  .oid {
    font-size: 11px;
    color: var(--muted);
  }
  .mono {
    font-family: var(--mono);
  }
  .fetchbtn {
    height: 24px;
    padding: 0 9px;
    font-size: 11.5px;
  }
  .ferr {
    color: var(--bad-ink);
    font-size: 11px;
  }
</style>
