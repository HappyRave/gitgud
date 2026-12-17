<script lang="ts">
  import { tick, untrack, type Snippet } from "svelte";
  import { capFit, snapTop } from "$lib/capFit";
  import { SvelteMap } from "svelte/reactivity";
  import {
    propertyMerge,
    propertyMergeCheck,
    propertyMergeDraft,
    type MergeCheck,
    type MergeRow,
    type PropertyMerge,
    type RowPick,
  } from "$lib/api";
  import { inTextField } from "$lib/keys";
  import { clock } from "$lib/time";
  import {
    type Choice,
    type Filter,
    choiceOf,
    matches,
    openClashes,
    picksSince,
    resultSources,
    resultText,
    toPicks,
  } from "$lib/merge/property";
  import { TINT } from "$lib/model/compare";
  import { setModelShading } from "$lib/prefs.svelte";
  import { getRepoProgress } from "$lib/repo/activity";
  import { sameData } from "$lib/same";
  import FileName from "./FileName.svelte";
  import Icon from "./Icon.svelte";
  import ModelViewer from "./ModelViewer.svelte";

  const repoProgress = getRepoProgress();

  let {
    repoId,
    path,
    revision,
    yoursLabel,
    theirsLabel,
    busy = false,
    suspended = false,
    onresolve,
    tools,
    onback,
    onfallbacktext,
  }: {
    repoId: number;
    path: string;
    revision: number;
    yoursLabel: string;
    theirsLabel: string;
    busy?: boolean;
    suspended?: boolean;
    onresolve: (picks: RowPick[]) => void;
    /** More controls for the file's bar. */
    tools?: Snippet;
    /** LFS files: back to picking a side. */
    onback?: () => void;
    /** The file can't be merged by property: fall back to another resolver. */
    onfallbacktext: (reason: string) => void;
  } = $props();

  /** One-sided rows and clash slices shown before incremental pagination. */
  const SHOWN = 400;
  const CLASH_STEP = 200;

  let merge = $state<PropertyMerge | null>(null);
  const picks = new SvelteMap<string, Choice>();
  let filter = $state<Filter>("all");
  let currentId = $state<string | null>(null);
  let editing = $state<{ id: string; value: string } | null>(null);
  let showAll = $state(false);
  let clashLimit = $state(CLASH_STEP);
  let check = $state<MergeCheck | null>(null);
  let checkError = $state<string | null>(null);
  /** The 3D result pane (R9, A: built on demand from the picks of that moment). */
  let resultOpen = $state(false);
  let built = $state<{ picks: Map<string, Choice>; at: string; bust: number } | null>(null);
  let building = $state(false);
  let buildError = $state<string | null>(null);
  let buildSeq = 0;
  let loadedFileKey = "";
  let resultEl = $state<HTMLElement | null>(null);
  let editInput = $state<HTMLInputElement | null>(null);
  const has3d = $derived(/\.(unity|prefab)$/i.test(path));

  const rows = $derived(merge?.rows ?? []);
  const rowStats = $derived.by(() => {
    const clashes: MergeRow[] = [];
    const oneSidedAll: MergeRow[] = [];
    let totalClashes = 0;
    for (const r of rows) {
      if (r.source === "clash") {
        totalClashes += 1;
      }
      if (!matches(r, filter)) {
        continue;
      }
      if (r.source === "clash") {
        clashes.push(r);
      } else {
        oneSidedAll.push(r);
      }
    }
    return { clashes, oneSidedAll, totalClashes };
  });
  const clashesAll = $derived(rowStats.clashes);
  const clashes = $derived.by(() => {
    if (clashesAll.length <= clashLimit) {
      return clashesAll;
    }
    const idx = currentId ? clashesAll.findIndex((r) => r.id === currentId) : -1;
    const end = idx >= clashLimit ? idx + 1 : clashLimit;
    return clashesAll.slice(0, end);
  });
  const oneSidedAll = $derived(rowStats.oneSidedAll);
  const oneSided = $derived(showAll ? oneSidedAll : oneSidedAll.slice(0, SHOWN));
  const navigable = $derived([...clashes, ...oneSided]);
  const totalClashes = $derived(rowStats.totalClashes);
  const current = $derived(navigable.find((r) => r.id === currentId) ?? null);
  const pickSummary = $derived.by(() => {
    let leftCount = 0;
    let yours = 0;
    let theirs = 0;
    let edited = 0;
    for (const r of rows) {
      if (r.source === "clash" && !picks.has(r.id)) {
        leftCount += 1;
      }
      const c = choiceOf(r, picks);
      if (c === "yours") {
        yours += 1;
      } else if (c === "theirs") {
        theirs += 1;
      } else if (c) {
        edited += 1;
      }
    }
    return { left: leftCount, kept: { yours, theirs, edited } };
  });
  const left = $derived(pickSummary.left);
  const kept = $derived(pickSummary.kept);

  $effect(() => {
    const key = `${repoId}:${path}:${revision}`;
    const fileKey = `${repoId}:${path}`;
    let stale = false;
    untrack(() => {
      if (!has3d && resultOpen) {
        resultOpen = false;
      }
      if (fileKey !== loadedFileKey) {
        loadedFileKey = fileKey;
        editing = null;
        merge = null;
        picks.clear();
        filter = "all";
        showAll = false;
        clashLimit = CLASH_STEP;
        currentId = null;
        check = null;
        checkError = null;
        built = null;
        building = false;
        buildError = null;
        buildSeq += 1;
      }
    });
    repoProgress.activity("Loading property merge…", () => propertyMerge(repoId, path)).then(
      (m) => {
        if (stale || key !== `${repoId}:${path}:${revision}`) {
          return;
        }
        // A status read that left the conflict as it was keeps the picks' check and the 3D result.
        if (sameData(m, merge)) {
          return;
        }
        const ids = new Set(m.rows.map((r) => r.id));
        for (const id of [...picks.keys()]) {
          if (!ids.has(id)) {
            picks.delete(id);
          }
        }
        merge = m;
        if (!currentId || !ids.has(currentId)) {
          currentId = m.rows[0]?.id ?? null;
        }
        built = null;
        building = false;
        buildSeq += 1;
        if (has3d && resultOpen) {
          buildResult();
        }
      },
      (err) => {
        if (!stale) {
          onfallbacktext(String(err));
        }
      },
    );
    return () => {
      stale = true;
    };
  });

  // The integrity check runs on the result once every clash has a pick.
  $effect(() => {
    if (!merge || left > 0) {
      check = null;
      return;
    }
    const sent = toPicks(rows, picks);
    let stale = false;
    const timer = setTimeout(() => {
      repoProgress.activity("Checking property merge…", () => propertyMergeCheck(repoId, path, sent)).then(
        (c) => {
          if (!stale) {
            check = c;
            checkError = null;
          }
        },
        (err) => {
          if (!stale) {
            checkError = String(err);
          }
        },
      );
    }, 250);
    return () => {
      stale = true;
      clearTimeout(timer);
    };
  });

  const since = $derived(built ? picksSince(rows, built.picks, picks) : 0);
  const sources = $derived(built ? resultSources(rows, built.picks) : null);

  function buildResult() {
    if (!merge) {
      return;
    }
    const snapshot = new Map(picks);
    // A newer build, another file or a changed conflict moves `buildSeq` on.
    const seq = ++buildSeq;
    building = true;
    buildError = null;
    repoProgress.activity("Drafting merged Unity file…", () => propertyMergeDraft(repoId, path, toPicks(rows, snapshot))).then(
      () => {
        if (seq !== buildSeq) {
          return;
        }
        const at = clock(Date.now() / 1000);
        built = { picks: snapshot, at, bust: (built?.bust ?? 0) + 1 };
        building = false;
      },
      (err) => {
        if (seq === buildSeq) {
          buildError = String(err);
          building = false;
        }
      },
    );
  }

  function toggleResult() {
    resultOpen = !resultOpen;
    if (resultOpen) {
      setModelShading("changes");
      if (!built || since > 0) {
        buildResult();
      }
    }
  }

  function choose(row: MergeRow, choice: Choice) {
    currentId = row.id;
    picks.set(row.id, choice);
    if (row.source === "clash") {
      const at = navigable.indexOf(row);
      const next = navigable.find((r, i) => i > at && r.source === "clash" && !picks.has(r.id));
      if (next) {
        currentId = next.id;
      }
    }
  }

  /** Every clash to one side; one-sided changes keep their own. */
  function pickAll(side: "yours" | "theirs") {
    for (const row of rows) {
      if (row.source === "clash") {
        picks.set(row.id, side);
      }
    }
  }

  function startEdit(row: MergeRow) {
    if (!row.editable) {
      return;
    }
    currentId = row.id;
    const c = choiceOf(row, picks);
    const value =
      typeof c === "object" && c !== null ? c.custom : ((c === "theirs" ? row.theirsRaw : row.yoursRaw) ?? "").trim();
    editing = { id: row.id, value };
    tick().then(() => editInput?.focus());
  }

  function commitEdit(row: MergeRow) {
    if (editing?.id !== row.id) {
      return;
    }
    picks.set(row.id, { custom: editing.value });
    editing = null;
  }

  function save() {
    if (!merge || left > 0 || busy) {
      return;
    }
    onresolve(toPicks(rows, picks));
  }

  function move(step: number) {
    if (navigable.length === 0) {
      return;
    }
    const at = current ? navigable.indexOf(current) : -1;
    const next = navigable[Math.max(0, Math.min(navigable.length - 1, at + step))];
    currentId = next.id;
    document.getElementById(`pm-${next.id}`)?.scrollIntoView({ block: "nearest" });
  }

  function onKeydown(event: KeyboardEvent) {
    if (
      suspended ||
      editing ||
      event.altKey ||
      event.metaKey ||
      inTextField(event.target) ||
      (event.target instanceof Node && resultEl?.contains(event.target))
    ) {
      return;
    }
    if (event.ctrlKey) {
      if (event.key === "Enter") {
        event.preventDefault();
        save();
      }
      return;
    }
    if ((event.key === "r" || event.key === "R") && resultOpen && !building) {
      event.preventDefault();
      buildResult();
      return;
    }
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      move(event.key === "ArrowDown" ? 1 : -1);
      return;
    }
    if (!current) {
      return;
    }
    if (event.key === "1" || event.key === "2") {
      event.preventDefault();
      choose(current, event.key === "1" ? "yours" : "theirs");
    } else if (event.key === "e" || event.key === "E") {
      if (current.editable) {
        event.preventDefault();
        startEdit(current);
      }
    }
  }

  const FILTERS: { id: Filter; label: string; count: (m: PropertyMerge) => number }[] = [
    { id: "all", label: "All", count: (m) => m.rows.length },
    { id: "clashes", label: "Clashes", count: (m) => m.clashes },
    { id: "yours", label: "Yours", count: (m) => m.yours },
    { id: "theirs", label: "Theirs", count: (m) => m.theirs },
    { id: "objects", label: "Objects added / deleted", count: (m) => m.objects },
  ];

  const sideName = (side: "yours" | "theirs") => (side === "yours" ? yoursLabel : theirsLabel);
</script>

<svelte:window onkeydown={onKeydown} />

{#snippet valueCell(row: MergeRow, side: "yours" | "theirs")}
  {@const text = side === "yours" ? row.yours : row.theirs}
  {@const chosen = choiceOf(row, picks) === side}
  {@const unchanged = row.source !== "clash" && row.source !== side}
  <button
    type="button"
    class="v {side}"
    class:choice={row.source === "clash"}
    class:chosen
    class:settled={row.source === "clash" && choiceOf(row, picks) !== null}
    class:same={unchanged && !chosen}
    title={text ?? "absent"}
    aria-label="{sideName(side)}: {text ?? 'absent'}"
    onclick={(e) => {
      e.stopPropagation();
      choose(row, side);
    }}
    >{#if row.source === "clash"}<span class="val">{text ?? "—"}</span><span class="k">{side === "yours" ? 1 : 2}</span>{:else}{text ?? "—"}{/if}</button
  >
{/snippet}

{#snippet tableRow(row: MergeRow)}
  {@const choice = choiceOf(row, picks)}
  {@const result = resultText(row, choice)}
  <tr
    id="pm-{row.id}"
    class:clash={row.source === "clash"}
    class:active={row.id === currentId}
    onclick={() => (currentId = row.id)}
  >
    <td class="prop">
      <div class="obj">{row.objectPath}{#if row.component}<span class="comp">{" › "}{row.component}</span>{/if}</div>
      <div class="pname mono">{row.property}</div>
    </td>
    <td><span class="v base" title={row.base ?? "absent"}>{row.base ?? "—"}</span></td>
    <td>{@render valueCell(row, "yours")}</td>
    <td>{@render valueCell(row, "theirs")}</td>
    <td class="res">
      {#if editing?.id === row.id}
        <span class="editrow">
          <input
            bind:this={editInput}
            type="text"
            aria-label="Edit {row.property}"
            bind:value={editing.value}
            onkeydown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                commitEdit(row);
              } else if (e.key === "Escape") {
                e.preventDefault();
                editing = null;
              }
            }}
          />
          <button type="button" class="sm" onclick={() => commitEdit(row)}>Set</button>
        </span>
      {:else if result === null}
        <span class="v need">pick 1 · 2{row.editable ? " · E" : ""}</span>
      {:else}
        <div class="made">
        <span class="v out" title={result}>{result}</span>
        {#if typeof choice === "object"}
          <span class="chip edited" {@attach capFit(12)} {@attach snapTop}>edited</span>
        {:else if choice}
          <span class="chip {choice}" {@attach capFit(12)} {@attach snapTop}>{choice}</span>
        {/if}
        {#if row.editable}
          <button
            type="button"
            class="edit"
            {@attach capFit(18)}
            {@attach snapTop}
            aria-label="Edit {row.property}"
            title="Edit (E)"
            onclick={(e) => {
              e.stopPropagation();
              startEdit(row);
            }}>E</button
          >
        {/if}
        </div>
      {/if}
    </td>
  </tr>
  {#if row.id === currentId && (row.kind === "order" || row.yoursDetail.length > 0 || row.theirsDetail.length > 0)}
    <tr class="detail">
      <td colspan="5">
        {#if row.kind === "order"}
          <p class="dh">Both of you added items here. Both are kept; which comes first?</p>
        {/if}
        <div class="sides">
          {#each ["yours", "theirs"] as const as side (side)}
            {@const lines = side === "yours" ? row.yoursDetail : row.theirsDetail}
            {#if lines.length > 0}
              <button type="button" class="card {side}" class:chosen={choiceOf(row, picks) === side} onclick={() => choose(row, side)}>
                <b>
                  {#if row.kind === "order"}
                    {side === "yours" ? "Yours" : "Theirs"} first
                  {:else}
                    {sideName(side)}'s changes to it
                  {/if}
                  <span class="k">{side === "yours" ? 1 : 2}</span>
                </b>
                {#each lines as line, i (i)}
                  <span class="mono">{line}</span>
                {/each}
              </button>
            {/if}
          {/each}
        </div>
      </td>
    </tr>
  {/if}
{/snippet}

<section class="umt" aria-label="Merge by property for {path}">
  <div class="fbar wrap">
    <FileName {path} />
    {#if merge && totalClashes > 0}
      <span>· {left === 0 ? "every clash picked" : `${left} ${left === 1 ? "clash" : "clashes"} left`}</span>
    {/if}
    <span class="r">
      {@render tools?.()}
      {#if totalClashes > 0}
        <button type="button" class="sm" title="Pick {yoursLabel} for every clash" onclick={() => pickAll("yours")}>All yours</button>
        <button type="button" class="sm" title="Pick {theirsLabel} for every clash" onclick={() => pickAll("theirs")}>All theirs</button>
      {/if}
      {#if onback}
        <button type="button" class="sm" onclick={onback}>Pick a side instead</button>
      {/if}
      {#if has3d}
        <button type="button" class="sm" class:on={resultOpen} disabled={!merge} aria-pressed={resultOpen} onclick={toggleResult}>Result in 3D</button>
      {/if}
      <button type="button" class="pri sm" disabled={!merge || left > 0 || busy} onclick={save}>Save and mark resolved</button>
    </span>
  </div>

  {#if !merge}
    <p class="note">Reading the three versions…</p>
  {:else}
    <div class="body" class:split={has3d && resultOpen}>
    <div class="left">
    <div class="pills" role="group" aria-label="Show">
      {#each FILTERS as f (f.id)}
        <button type="button" class="chip sm" class:on={filter === f.id} aria-pressed={filter === f.id} onclick={() => (filter = f.id)}>
          {f.label} <span class="n">{f.count(merge)}</span>
        </button>
      {/each}
    </div>
    <div class="scroll">
      {#if rows.length === 0}
        <p class="note">Both sides made the same changes: save to take them.</p>
      {:else}
        <table class="tbl" aria-label="Changes">
          <thead>
            <tr>
              <th>Object › Component › Property</th>
              <th>Base</th>
              <th class="col-yours">{yoursLabel} <span class="k">1</span></th>
              <th class="col-theirs">{theirsLabel} <span class="k">2</span></th>
              <th>Result <span class="k">E</span></th>
            </tr>
          </thead>
          <tbody>
            {#if clashes.length > 0}
              <tr class="grp-row"><td colspan="5">Clashes · {left} to pick</td></tr>
              {#each clashes as row (row.id)}
                {@render tableRow(row)}
              {/each}
              {#if clashes.length < clashesAll.length}
                <tr class="more">
                  <td colspan="5">
                    {clashesAll.length - clashes.length} more clashes
                    <button type="button" class="sm" onclick={() => (clashLimit += CLASH_STEP)}>Show more</button>
                  </td>
                </tr>
              {/if}
            {/if}
            {#if oneSidedAll.length > 0}
              <tr class="grp-row"><td colspan="5">Changed on one side · applied · {oneSidedAll.length}</td></tr>
              {#each oneSided as row (row.id)}
                {@render tableRow(row)}
              {/each}
              {#if oneSided.length < oneSidedAll.length}
                <tr class="more">
                  <td colspan="5">
                    {oneSidedAll.length - oneSided.length} more
                    <button type="button" class="sm" onclick={() => (showAll = true)}>Show all</button>
                  </td>
                </tr>
              {/if}
            {/if}
          </tbody>
        </table>
      {/if}

      {#if left === 0}
        <section class="summary" aria-label="Merge summary">
          <b>The result keeps {kept.yours} change{kept.yours === 1 ? "" : "s"} from {yoursLabel}, {kept.theirs} from {theirsLabel}{kept.edited ? `, ${kept.edited} edited` : ""}.</b>
          {#if checkError}
            <span class="bad">{checkError}</span>
          {:else if !check}
            <span class="muted">Checking the result…</span>
          {:else if check.issues.length === 0}
            <span class="ok"><Icon name="check" /> No broken references or duplicate fileIDs</span>
          {:else}
            <span class="bad"><Icon name="warning" /> {check.issues.length} issue{check.issues.length === 1 ? "" : "s"} in the result:</span>
            <ul>
              {#each check.issues as issue, i (i)}
                <li>{issue.detail}</li>
              {/each}
            </ul>
          {/if}
          <span class="muted">Saving writes the file and stages it{onback ? "; git stores it in LFS again" : ""}. Ctrl+Z undoes it.</span>
        </section>
      {/if}
    </div>
    </div>
    {#if has3d && resultOpen}
      <section class="result" bind:this={resultEl} aria-label="Merged result in 3D">
        <div class="ph">
          <span class="name">Result{built ? ` · built ${built.at}` : ""}</span>
          {#if building}<span class="ct">· building…</span>{/if}
        </div>
        {#if since > 0 && !building && !buildError}
          <div class="stale" role="status">
            Out of date · {since} pick{since === 1 ? "" : "s"} since
            <span class="grow"></span>
            <button type="button" class="sm" onclick={buildResult}><span class="run">Rebuild <span class="k">R</span></span></button>
          </div>
        {/if}
        {#if buildError}
          <div class="stale" role="alert">
            <span class="bad">{buildError}</span>
            <span class="grow"></span>
            <button type="button" class="sm" onclick={buildResult}><span class="run">Retry <span class="k">R</span></span></button>
          </div>
        {:else if built}
          <div class="viewer">
            <ModelViewer {repoId} {path} after={{ label: "Merged result", at: { at: "draft" } }} bust={built.bust} {sources} />
          </div>
          <div class="legend" aria-label="Tint">
            <span><i style:background={TINT.yours}></i>from {yoursLabel}</span>
            <span><i style:background={TINT.theirs}></i>from {theirsLabel}</span>
            <span><i style:background={TINT.clash}></i>clash</span>
            <span class="muted">white: unchanged · Changes shading</span>
          </div>
        {:else}
          <p class="note">Building the result…</p>
        {/if}
      </section>
    {/if}
    </div>
  {/if}
</section>

<style>
  .umt {
    display: flex;
    flex-direction: column;
    min-height: 0;
    height: 100%;
  }
  .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    text-transform: none;
    letter-spacing: 0;
  }
  .fbar.wrap {
    flex-wrap: wrap;
    padding-block: 3px;
  }
  .fbar.wrap .r {
    flex-wrap: wrap;
    flex-shrink: 1;
  }
  .pills {
    display: flex;
    gap: 5px;
    padding: 6px 10px;
    border-bottom: 1px solid var(--line);
    flex-wrap: wrap;
  }
  .chip .n {
    font: 10.5px var(--mono);
    margin-left: 3px;
  }
  .scroll {
    flex: 1;
    overflow: auto;
    padding: 0 0 10px;
  }
  .body {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: minmax(0, 1fr);
  }
  .body.split {
    grid-template-columns: minmax(0, 1.4fr) minmax(320px, 1fr);
  }
  .left,
  .result {
    display: flex;
    flex-direction: column;
    min-height: 0;
    min-width: 0;
  }
  .result {
    border-left: 1px solid var(--line);
  }
  .result .viewer {
    flex: 1;
    min-height: 0;
    display: flex;
  }
  .stale {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 4px 10px;
    background: var(--warn);
    color: var(--warn-ink);
    font-size: 11.5px;
  }
  .legend {
    display: flex;
    flex-wrap: wrap;
    gap: 4px 12px;
    padding: 5px 10px;
    border-top: 1px solid var(--line);
    font-size: 11px;
  }
  .legend i {
    display: inline-block;
    width: 9px;
    height: 9px;
    border-radius: 2px;
    margin-right: 5px;
    vertical-align: -1px;
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--fg) 25%, transparent);
  }
  .tbl {
    width: 100%;
    border-collapse: collapse;
    font-size: 11.5px;
  }
  .tbl th {
    position: sticky;
    top: 0;
    z-index: var(--z-sticky);
    background: var(--panel);
    text-align: left;
    padding: 5px 8px;
    font-weight: 600;
    color: var(--muted);
    border-bottom: 1px solid var(--line);
    white-space: nowrap;
  }
  .tbl td {
    padding: 4px 8px;
    border-bottom: 1px solid var(--line);
    vertical-align: middle;
  }
  .tbl tr.active td {
    background: var(--hover);
  }
  .tbl tr.clash td:first-child {
    box-shadow: inset 3px 0 var(--bad-ink);
  }
  .grp-row td {
    background: var(--bg);
    font: 600 10px var(--mono);
    letter-spacing: 0.05em;
    text-transform: uppercase;
    color: var(--muted);
  }
  .tbl th.col-yours {
    color: var(--yours);
  }
  .tbl th.col-theirs {
    color: var(--theirs);
  }
  .obj {
    font-weight: 600;
    overflow-wrap: anywhere;
  }
  .comp {
    font-weight: 400;
    color: var(--muted);
  }
  .pname {
    color: var(--muted);
    font-size: 11px;
  }
  .v {
    display: inline-block;
    max-width: 260px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    vertical-align: middle;
    font: 11.5px var(--mono);
    padding: 1px 6px;
    /* The text keeps the column's edge; the box of a picked one hangs out. */
    margin-left: -7px;
    border-radius: 3px;
    border: 1px solid transparent;
    background: none;
    text-align: left;
  }
  .v.base,
  .v.same {
    color: var(--muted);
  }
  .v.same {
    opacity: 0.6;
  }
  button.v {
    cursor: default;
    height: auto;
  }
  button.v:hover:not(.choice) {
    border-color: var(--line);
  }
  button.v.choice:hover:not(.chosen) {
    border-color: currentColor;
    background: var(--hover);
  }
  .v.yours {
    color: var(--yours);
  }
  .v.theirs {
    color: var(--theirs);
  }
  /* Boxed: something to pick. A value already applied is plain, though clicking it still takes it. */
  .v.choice {
    display: inline-flex;
    justify-content: space-between;
    align-items: baseline;
    gap: 10px;
    min-width: 64px;
    border-color: currentColor;
    background: var(--panel);
  }
  .v.choice .val {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .v.choice.settled:not(.chosen) {
    border-color: var(--line);
  }
  .v.choice.yours.chosen {
    background: var(--yours-bg);
  }
  .v.choice.theirs.chosen {
    background: var(--theirs-bg);
  }
  .v.need {
    color: var(--bad-ink);
    border: 1px dashed var(--bad-ink);
  }
  .res {
    white-space: nowrap;
  }
  .made {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 54px 24px;
    align-items: center;
  }
  .made .v {
    justify-self: start;
    max-width: calc(100% + 7px);
  }
  .made .edit {
    grid-column: 3;
    justify-self: end;
  }
  span.chip {
    justify-self: start;
    display: inline-flex;
    align-items: center;
    font: 600 9.5px var(--mono);
    padding: 0 5px;
    border-radius: 8px;
    margin-left: 4px;
    vertical-align: middle;
  }
  .chip.yours {
    background: var(--yours-bg);
    color: var(--yours);
  }
  .chip.theirs {
    background: var(--theirs-bg);
    color: var(--theirs);
  }
  .chip.edited {
    background: var(--hover);
    color: var(--fg);
  }
  .edit {
    height: 18px;
    padding: 0 5px;
    margin-left: 4px;
    font: 10px var(--mono);
    color: var(--muted);
  }
  .editrow {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  .editrow input {
    min-width: 90px;
    height: 22px;
    font: 11px var(--mono);
  }
  .detail td {
    background: var(--hover);
  }
  .dh {
    margin: 2px 0 6px;
    font-weight: 600;
  }
  .sides {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 8px;
  }
  .card {
    display: grid;
    gap: 2px;
    text-align: left;
    padding: 6px 9px;
    border: 1px solid var(--line);
    border-radius: 5px;
    background: var(--panel);
    height: auto;
    cursor: default;
  }
  .card.yours {
    border-top: 2px solid var(--yours);
  }
  .card.theirs {
    border-top: 2px solid var(--theirs);
  }
  .card.chosen.yours {
    background: var(--yours-bg);
  }
  .card.chosen.theirs {
    background: var(--theirs-bg);
  }
  .more td {
    color: var(--muted);
  }
  .summary {
    display: grid;
    gap: 4px;
    margin: 12px 10px 0;
    padding: 10px 12px;
    border: 1px solid var(--line);
    border-radius: 6px;
    background: var(--panel);
    font-size: 12px;
  }
  .summary ul {
    margin: 0;
    padding-left: 18px;
  }
  .note {
    margin: 10px;
    color: var(--muted);
  }
</style>
