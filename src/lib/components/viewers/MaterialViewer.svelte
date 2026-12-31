<script lang="ts">
  import { onDestroy, untrack } from "svelte";
  import { type MaterialView, materialUsers, materialView } from "$lib/api";
  import { Failure } from "$lib/failure";
  import { imageUrl } from "$lib/images";
  import type { ViewerProps } from "$lib/viewers/props";
  import type { ModelSide, Opened } from "$lib/model/open";
  import { toVersion } from "$lib/model/source";
  import { VersionPair, versionKey } from "$lib/viewers/sides.svelte";
  import { previewTexture } from "$lib/model/previewTexture";
  import { setShaderBase, setViewerChoice, shaderBase, viewerChoice } from "$lib/prefs.svelte";
  import { fileName, plural } from "$lib/text";
  import { diffMaterial, type MaterialShape, materialPill, SHAPE_LABEL, SHAPES } from "$lib/viewers/material";
  import { whileFreshAfter } from "$lib/whileFresh";
  import LfsBinaryCard from "$lib/components/lfs/LfsBinaryCard.svelte";
  import LoadingBar from "$lib/components/chrome/LoadingBar.svelte";
  import Seg from "$lib/components/chrome/Seg.svelte";
  import SideError from "./SideError.svelte";
  import ModelViewer from "./ModelViewer.svelte";

  let {
    repoId,
    path,
    before = null,
    after,
    bust = 0,
    meta = null,
    onfetch,
  }: ViewerProps = $props();

  const pair = new VersionPair<MaterialView>((side) => materialView(repoId, side.path ?? path, toVersion(side.at)));
  /** Null while the search for them runs. */
  let users = $state<string[] | null>(null);
  let user = $state<string | null>(null);
  let usersError = $state<string | null>(null);
  let shape = $state<MaterialShape>(untrack(() => viewerChoice(path, "shape", SHAPES)));
  let showAll = $state(false);

  $effect(() => {
    void versionKey(repoId, path, bust, before, after);
    return untrack(() => {
      users = null;
      usersError = null;
      showAll = false;
      void pair.load(before, after);
      // A search through the whole repo: not for a file only passed over, unless its mesh shows first.
      return whileFreshAfter(
        shape === "mesh" ? 0 : 200,
        () => materialUsers(repoId, after.path ?? path, toVersion(after.at)),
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

  onDestroy(() => pair.clear());

  const diff = $derived(pair.after ? diffMaterial(pair.before, pair.after) : null);
  /** An approximated shader's texture properties, either version's, for the Base map picker. */
  const baseSlots = $derived(
    pair.after?.material.approximated
      ? [...new Set([...(pair.before?.material.textures ?? []), ...pair.after.material.textures].map((t) => t.property))]
      : [],
  );
  const shaderName = $derived(pair.after?.material.shader ?? "");
  const baseChoice = $derived.by(() => {
    const picked = shaderBase(shaderName);
    return picked && baseSlots.includes(picked) ? picked : (pair.after?.material.baseProperty ?? baseSlots[0] ?? "");
  });
  const shown = $derived(shape === "mesh" && !user ? "sphere" : shape);
  /** On a mesh that uses the material, rather than a primitive built for it. */
  const onMesh = $derived(shown === "mesh" && !!user);
  const rows = $derived(diff ? (showAll || !pair.before ? diff.rows : diff.rows.filter((r) => r.changed)) : []);
  const hidden = $derived(diff && pair.before ? diff.rows.length - diff.changed : 0);

  function pick(s: MaterialShape) {
    shape = s;
    setViewerChoice(path, "shape", s);
  }

  async function opener(side: ModelSide): Promise<Opened> {
    const view = side === before ? pair.before : pair.after;
    if (!view) {
      return { model: null, error: (side === before && pair.beforeError) || new Failure(`${path} is not in that version`, "notInVersion") };
    }
    const { primitiveModel } = await import("$lib/model/primitive");
    const prim = shown === "mesh" ? "sphere" : shown;
    return { model: primitiveModel(prim, view, (p) => previewTexture(imageUrl(repoId, p, side.at, bust))), error: null };
  }

  const swatch = (c: [number, number, number, number] | null) =>
    c ? `rgb(${c
      .slice(0, 3)
      .map((v) => Math.round(Math.min(1, Math.max(0, v)) * 255))
      .join(" ")})` : null;
</script>

{#snippet shapes()}
  <Seg
    label="Preview shape"
    options={SHAPES.map((value) => {
      const off = value === "mesh" && !user;
      const why = users ? "No prefab or model in the repo uses this material" : "Searching for what uses this material…";
      return { value, label: SHAPE_LABEL[value], disabled: off, title: off ? (usersError ?? why) : undefined };
    })}
    value={shown}
    onpick={pick}
  />
  {#if baseSlots.length}
    <label class="base"
      >Base map
      <select
        aria-label="Base map"
        title="Texture displayed as base map (saved per shader)"
        value={baseChoice}
        onchange={(e) => setShaderBase(shaderName, e.currentTarget.value)}
      >
        {#each baseSlots as p (p)}<option value={p}>{p}</option>{/each}
      </select></label
    >
  {/if}
  {#if shown === "mesh" && users && users.length > 1}
    <select class="users" aria-label="Mesh that uses this material" bind:value={user}>
      {#each users as u (u)}<option value={u}>{fileName(u)}</option>{/each}
    </select>
  {/if}
{/snippet}

<div class="mat">
  {#if !pair.after && !pair.error}
    <p class="state"><LoadingBar label="Reading the material…" /></p>
  {:else if pair.error || !pair.after}
    {#if meta?.after?.lfs && pair.error?.kind === "notDownloaded"}
      <div class="state"><LfsBinaryCard {path} {meta} {onfetch} /></div>
    {:else}
      <div class="state"><SideError label={after.label} error={pair.error ?? "Material couldn't be read"} meta={meta?.after} {onfetch} /></div>
    {/if}
  {:else}
    {@const afterMat = pair.after}
    <div class="stage">
      <!-- One stage for every shape: switching reloads the models, not the WebGL context. -->
      <ModelViewer
        {repoId}
        path={onMesh && user ? user : path}
        before={onMesh && user && before ? { label: before.label, at: before.at } : before}
        after={onMesh && user ? { label: after.label, at: after.at } : after}
        {bust}
        meta={onMesh ? null : meta}
        onfetch={onMesh ? undefined : onfetch}
        opener={onMesh ? undefined : opener}
        variant="{shown}|{baseChoice}"
        chrome={shapes}
      />
    </div>
    <div class="table">
      {#if before && pair.beforeError}
        <SideError label={before.label} error={pair.beforeError} meta={meta?.before} {onfetch} />
      {/if}
      <table>
        <thead>
          <tr>
            <th>Property</th>
            {#if before}<th>{before.label}</th>{/if}
            <th>{after.label}</th>
          </tr>
        </thead>
        <tbody>
          {#each rows as r, ri (ri)}
            <tr class:stale={r.after?.stale ?? r.before?.stale}>
              <td title={r.key}>{r.label}{#if r.after?.stale ?? r.before?.stale}<span class="tag">stale</span>{/if}</td>
              {#if before}
                <td>
                  {#if r.before?.color}<span class="sw" style:background={swatch(r.before.color)}></span>{/if}{r.before?.value ?? "—"}
                </td>
              {/if}
              <td class:mod={r.changed}>
                {#if r.after?.color}<span class="sw" style:background={swatch(r.after.color)}></span>{/if}{r.after?.value ?? "—"}
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
    <div class="cap">
      <span class="pill">{materialPill(afterMat)}</span>
      {#if pair.before && diff}
        <b>{diff.changed} changed</b>
        {#each diff.keywordsAdded as k (k)}· keyword <span class="d-add">+{k}</span>{/each}
        {#each diff.keywordsRemoved as k (k)}· keyword <span class="d-del">−{k}</span>{/each}
        {#if hidden > 0}
          · {showAll ? "all shown" : `${hidden} unchanged hidden`}
          <button type="button" class="tbtn solo" onclick={() => (showAll = !showAll)}>{showAll ? "Changes only" : "Show all"}</button>
        {/if}
      {:else}
        <b>{plural(afterMat.properties.length, "property", "properties")}</b>
        {#if afterMat.keywords.length}· keywords {afterMat.keywords.join(" ")}{/if}
      {/if}
    </div>
  {/if}
</div>

<style>
  .mat {
    display: grid;
    /* In a short slot the table gives way first, down to nothing; the stage keeps a floor. */
    grid-template-rows: minmax(96px, 1fr) minmax(0, auto) auto;
    height: 100%;
    min-height: 0;
    background: var(--panel);
  }
  .stage {
    min-height: 0;
    display: flex;
  }
  .mat .stage > :global(*) {
    flex: 1;
    min-height: 0;
  }
  .table {
    max-height: 40vh;
    overflow: auto;
    border-top: 1px solid var(--line);
  }
  table {
    width: 100%;
    border-collapse: collapse;
    font-size: 11.5px;
  }
  th,
  td {
    text-align: left;
    padding: 3px 10px;
    border-bottom: 1px solid var(--line);
    vertical-align: middle;
  }
  th {
    color: var(--muted);
    font-weight: 500;
    position: sticky;
    top: 0;
    background: var(--panel);
  }
  td + td {
    font-family: var(--mono);
    font-size: 11px;
  }
  td.mod {
    background: var(--warn);
    color: var(--warn-ink);
  }
  tr.stale td:first-child {
    color: var(--muted);
  }
  .tag {
    margin-left: 6px;
    font-size: 10px;
    padding: 0 5px;
    border-radius: 999px;
    background: var(--hover);
    color: var(--muted);
  }
  .sw {
    display: inline-block;
    width: 10px;
    height: 10px;
    margin-right: 5px;
    border-radius: 2px;
    border: 1px solid var(--line);
    vertical-align: -1px;
  }
  .users {
    font-size: 10.5px;
    max-width: 180px;
  }
  .base {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font-size: 10.5px;
  }
  .base select {
    font-size: 10.5px;
    max-width: 140px;
  }
</style>
