<script lang="ts">
  import { onDestroy } from "svelte";
  import {
    conflictSides,
    lfsFetchObject,
    propertyMergeOffer,
    type BinarySide,
    type ConflictSides,
    type LfsLock,
    type MergeOffer,
    type MergeSide,
  } from "$lib/api";
  import { inTextField } from "$lib/keys";
  import { formatSizeDelta, imageFormatLabel, imageUrl, isImage } from "$lib/images";
  import { sideKey } from "$lib/keys";
  import { SideFetches } from "$lib/lfs/fetch.svelte";
  import { formatBytes, plural } from "$lib/text";
  import { viewerFor } from "$lib/viewers/route";
  import { getRepoProgress } from "$lib/repo/activity";
  import FileName from "$lib/components/chrome/FileName.svelte";
  import FetchLfsButton from "$lib/components/lfs/FetchLfsButton.svelte";
  import FilePreview from "$lib/components/viewers/FilePreview.svelte";
  import LockIcon from "$lib/components/chrome/LockIcon.svelte";
  import ImageDiff from "$lib/components/viewers/ImageDiff.svelte";

  let {
    repoId,
    path,
    revision,
    yoursLabel,
    theirsLabel,
    busy = false,
    suspended = false,
    lock = null,
    note = null,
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
    /** Why this view shows rather than a better one. */
    note?: string | null;
    onpick: (side: MergeSide) => void;
    /** Unity YAML: offered when all three versions can be merged by property (R9). */
    onmergebyproperty?: () => void;
  } = $props();

  const repoProgress = getRepoProgress();
  const file = $derived(`${repoId}:${path}`);
  let shownFile = "";

  let sides = $state<ConflictSides | null>(null);
  let error = $state<string | null>(null);
  /** Moves when `sides` do, so the previews read them again. */
  let bust = $state(0);
  let reads = 0;
  const fetches = new SideFetches<MergeSide>("yours", "theirs");

  let offer = $state<MergeOffer | null>(null);
  let offerError = $state<string | null>(null);
  let fetchingOffer = $state(false);

  $effect(() => {
    void revision;
    if (file !== shownFile) {
      shownFile = file;
      sides = null;
      error = null;
      offer = null;
      offerError = null;
      fetchingOffer = false;
      fetches.reset();
    }
    void repoProgress.activity("Loading conflict…", readSides);
  });

  onDestroy(() => {
    reads++;
    fetches.reset();
  });

  /** Reads both sides again; the previews and the offer follow only when one changed. */
  async function readSides() {
    const read = ++reads;
    try {
      const next = await conflictSides(repoId, path);
      if (read !== reads) {
        return;
      }
      error = null;
      if (JSON.stringify(next) !== JSON.stringify(sides)) {
        sides = next;
        bust = Math.max(bust + 1, revision);
        void readOffer();
      }
    } catch (err) {
      if (read === reads) {
        error = String(err);
      }
    }
  }

  async function readOffer() {
    if (!onmergebyproperty) {
      return;
    }
    const at = `${file}:${bust}`;
    offerError = null;
    try {
      const next = await propertyMergeOffer(repoId, path);
      if (at === `${file}:${bust}`) {
        offer = next;
      }
    } catch (err) {
      if (at === `${file}:${bust}`) {
        offerError = String(err);
      }
    }
  }

  /** Downloads LFS objects of this conflict, then shows what they bring. */
  async function download(objects: { oid: string; size: number }[]) {
    const [id, at, from] = [repoId, path, file];
    await repoProgress.runLfs(async () => {
      for (const { oid, size } of objects) {
        await lfsFetchObject(id, oid, size, at);
      }
    });
    if (from === file) {
      await readSides();
    }
  }

  async function fetchForMerge(missing: { oid: string; size: number }[]) {
    if (fetchingOffer) {
      return;
    }
    const from = file;
    fetchingOffer = true;
    offerError = null;
    try {
      await download(missing);
      // The common version isn't one of the sides, so fetching it alone changes neither.
      if (from === file) {
        await readOffer();
      }
    } catch (err) {
      if (from === file) {
        offerError = String(err);
      }
    } finally {
      if (from === file) {
        fetchingOffer = false;
      }
    }
  }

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

  async function fetchSide(info: Pick<BinarySide, "size" | "oid"> | null) {
    if (!info?.oid) {
      throw new Error(`${path} has no LFS object to fetch`);
    }
    await download([{ oid: info.oid, size: info.size }]);
  }
</script>

<svelte:window onkeydown={onKeydown} />

{#snippet about(info: BinarySide | null, side: MergeSide, delta: string | null)}
  {#if info}
    <span class="what">
      <span>{formatBytes(info.size)}</span>
      {#if delta}
        <span class="delta">{delta}</span>
      {/if}
      {#if info.lfs}
        {@const hydrated = info.hydrated !== false}
        <span class="badge lfs">LFS</span>
        <span class="pill" class:ok={hydrated} class:ptr={!hydrated} title={info.oid ? `sha256:${info.oid}` : undefined}>
          {hydrated ? "Downloaded" : "Not downloaded"}
        </span>
      {/if}
    </span>
    {#if info.lfs && info.hydrated === false && info.oid}
      <FetchLfsButton {fetches} {side} size={info.size} disabled={busy} fetch={() => fetchSide(info)} />
    {/if}
  {:else}
    <span class="what gone">Deleted on this side</span>
  {/if}
{/snippet}

{#snippet keep(side: MergeSide, key: string, label: string)}
  <button type="button" disabled={busy} onclick={() => onpick(side)}>
    <span class="run"><span class="k">{key}</span> {label}</span>
  </button>
{/snippet}

{#snippet keepPicture(which: "before" | "after")}
  {@render keep(which === "before" ? "yours" : "theirs", which === "before" ? "1" : "2", "Keep this one")}
{/snippet}

<section class="pick" aria-label="Pick a side for {path}">
  <div class="fbar">
    <FileName {path} />
    {#if fmtLabel}
      <span class="tag">{fmtLabel}</span>
    {/if}
    <span>{conflictKindLabel}</span>
    {#if lock}
      <span class="lockpill" class:theirs={!lock.ours} title="Locked by {lock.owner} since {lock.lockedAt}">
        <LockIcon size={10} /> {lock.ours ? "Locked by you" : `Locked by ${lock.owner}`}
      </span>
    {/if}
  </div>
  {#if note}
    <div class="flag note" role="status">{note}</div>
  {/if}
  {#if onmergebyproperty && !error}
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
            <span class="run">Merge by property… <span class="k">M</span></span>
          </button>
          <span class="muted">Opens the review. Nothing is written until you save.</span>
        </span>
      {:else if offer.kind === "needsFetch"}
        {@const total = offer.missing.reduce((n, m) => n + m.size, 0)}
        <b>Merge by property needs {offer.missing.map((m) => (m.side === "base" ? "the common version" : m.side === "yours" ? yoursLabel : theirsLabel)).join(" and ")}, not downloaded from LFS yet.</b>
        <span class="acts">
          <button type="button" class="pri" disabled={busy || fetchingOffer} onclick={() => offer?.kind === "needsFetch" && fetchForMerge(offer.missing)}>
            {fetchingOffer ? "Fetching…" : `Fetch ${offer.missing.length === 1 ? "it" : "them"} (${formatBytes(total)})`}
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
    {@const both = sides.yours != null && sides.theirs != null}
    {@const cards = [
      { side: "yours" as const, label: `Yours · ${yoursLabel}`, info: sides.yours, key: "1", delta: null },
      { side: "theirs" as const, label: `Theirs · ${theirsLabel}`, info: sides.theirs, key: "2", delta: theirsDelta },
    ]}
    {#if isImage(path) && (sides.yours || sides.theirs)}
      <div class="viewer">
        <ImageDiff
          {path}
          before={{ label: `Yours · ${yoursLabel}`, url: imageUrl(repoId, path, { at: "yours" }, bust) }}
          after={{ label: `Theirs · ${theirsLabel}`, url: imageUrl(repoId, path, { at: "theirs" }, bust) }}
          beforeMeta={sides.yours}
          afterMeta={sides.theirs}
          onfetch={(_, meta) => fetchSide(meta)}
          action={both ? keepPicture : undefined}
        />
      </div>
    {:else if viewerFor(path) && (sides.yours || sides.theirs)}
      <!-- One side deleted the file: the other is shown alone. -->
      {@const yours = { label: `Yours · ${yoursLabel}`, at: { at: "yours" as const } }}
      {#if both}
        <div class="heads">
          {#each cards as card (card.side)}
            <div class="head {card.side}">
              <b class="cut" title={card.label}>{card.label}</b>
              {@render about(card.info, card.side, card.delta)}
              <span class="sp"></span>
              {@render keep(card.side, card.key, "Keep this one")}
            </div>
          {/each}
        </div>
      {/if}
      <div class="viewer model">
        <FilePreview
          {repoId}
          {path}
          before={both ? yours : null}
          after={sides.theirs ? { label: `Theirs · ${theirsLabel}`, at: { at: "theirs" as const } } : yours}
          {bust}
          meta={{ before: both ? sides.yours : null, after: sides.theirs ?? sides.yours }}
          onfetch={(_, meta) => fetchSide(meta)}
        />
      </div>
    {/if}
    {#if !both || !(isImage(path) || viewerFor(path))}
      <div class="cards">
        {#each cards as card (card.side)}
          <div class="cd {card.side}">
            <b>{card.label}</b>
            {@render about(card.info, card.side, card.delta)}
            {@render keep(card.side, card.key, card.info ? "Keep this one" : "Keep it deleted")}
          </div>
        {/each}
      </div>
    {/if}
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
  .note {
    margin: 6px 10px 0;
    flex: none;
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
  .heads {
    flex: none;
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    border-bottom: 1px solid var(--line);
  }
  .head {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px 8px;
    min-width: 0;
    padding: 5px 10px;
    font-size: 11.5px;
  }
  .head.yours b {
    color: var(--yours);
  }
  .head.theirs b {
    color: var(--theirs);
  }
  .head .what {
    font: 11px var(--mono);
  }
  .pad {
    padding: 12px 16px 14px;
    margin: 0;
  }
  .cards + .pad {
    padding-top: 0;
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
</style>
