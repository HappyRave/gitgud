<script lang="ts">
  import { untrack } from "svelte";
  import {
    branches as readBranches,
    compare,
    compareFileDiff,
    compareStats,
    compareUnityDiff,
    predictMerge,
    stashes as readStashes,
    tags as readTags,
    type Branches,
    type ComparePoint,
    type CompareMode,
    type Comparison,
    type FileStat,
    type StashEntry,
    type TagInfo,
  } from "$lib/api";
  import { chipCounts, revisionEntries, revisionList, visibleFiles, type ChangesView } from "$lib/changes/rows";
  import { ChangesFilter } from "$lib/changes/state.svelte";
  import { inTextField, isFindKey } from "$lib/keys";
  import { fileSides, imageAt, pointLabel } from "$lib/compare/points";
  import { age, fullDate } from "$lib/time";
  import { launchItems } from "$lib/launch";
  import { prefs, setChangesView } from "$lib/prefs.svelte";
  import { getRepoProgress } from "$lib/repo/activity";
  import { plural } from "$lib/text";
  import ChangesBar from "./ChangesBar.svelte";
  import ContextMenu, { type MenuItem } from "./ContextMenu.svelte";
  import DiffBar from "./DiffBar.svelte";
  import FileDiffPane from "./FileDiffPane.svelte";
  import LineStat from "./LineStat.svelte";
  import LoadingBar from "./LoadingBar.svelte";
  import Icon from "./Icon.svelte";
  import RefPicker from "./RefPicker.svelte";
  import { provideViewerSlot } from "$lib/viewers/slot.svelte";
  import RevisionFiles from "./RevisionFiles.svelte";

  provideViewerSlot();

  let {
    repoId,
    revision = 0,
    a: initialA,
    b: initialB,
    mode: initialMode = null,
    file: initialFile = null,
    currentBranch = null,
    root = null,
    onlaunchfail,
    busy = false,
    suspended = false,
    ontake,
    onclose,
  }: {
    repoId: number;
    /** Changes whenever the status was re-read: a side that is the working copy is read again. */
    revision?: number;
    a: ComparePoint;
    b: ComparePoint;
    /** null: "what B brings" for two refs, as decided (R12 Q2). */
    mode?: CompareMode | null;
    /** The file shown first, when it's among the changed ones. */
    file?: string | null;
    /** The checked-out branch: B is predicted as a merge into it when A is this branch. */
    currentBranch?: string | null;
    /** The work tree, for the file rows' Explorer / terminal / editor menu. */
    root?: string | null;
    onlaunchfail?: (message: string) => void;
    busy?: boolean;
    suspended?: boolean;
    /** "Take B's version of this file" (R12 Q3). */
    ontake: (rev: string, path: string) => void;
    onclose: () => void;
  } = $props();

  /** Comparisons up to this many files open with every folder unfolded. */
  const OPEN_ALL = 300;
  /** Above this many files the lines aren't counted: git would read every one of them. */
  const STATS_MAX = 5000;

  // svelte-ignore state_referenced_locally
  let a = $state<ComparePoint>(initialA);
  // svelte-ignore state_referenced_locally
  let b = $state<ComparePoint>(initialB);
  // svelte-ignore state_referenced_locally
  let mode = $state<CompareMode>(initialMode ?? "brings");

  /** The comparison, with the points it compared: `a` / `b` may have been picked anew since. */
  let compared = $state.raw<{ c: Comparison; a: ComparePoint; b: ComparePoint } | null>(null);
  const result = $derived(compared?.c ?? null);
  let error = $state<string | null>(null);
  let loading = $state(false);
  let conflicts = $state<string[] | null>(null);

  let refs = $state.raw<{ branches: Branches | null; tags: TagInfo[]; stashes: StashEntry[]; error: string | null }>({
    branches: null,
    tags: [],
    stashes: [],
    error: null,
  });
  let stats = $state.raw<ReadonlyMap<string, FileStat>>(new Map());
  // svelte-ignore state_referenced_locally
  let file = $state<string | null>(initialFile);
  let split = $state(false);
  let text = $state(false);

  /** Reads the pickers' lists: at first, and whenever one opens, since branches come and go meanwhile. */
  async function readRefs() {
    const id = repoId;
    const [br, tg, st] = await Promise.allSettled([readBranches(id), readTags(id), readStashes(id)]);
    if (repoId !== id) {
      return;
    }
    const failed = [br, tg, st].find((r) => r.status === "rejected");
    refs = {
      branches: br.status === "fulfilled" ? br.value : refs.branches,
      tags: tg.status === "fulfilled" ? tg.value : refs.tags,
      stashes: st.status === "fulfilled" ? st.value : refs.stashes,
      error: failed ? String(failed.reason) : null,
    };
  }

  $effect(() => {
    void repoId;
    untrack(() => void readRefs());
  });

  const repoProgress = getRepoProgress();

  const withWorktree = $derived(a.kind === "worktree" || b.kind === "worktree");
  let lastAsked = "";

  $effect(() => {
    const [ra, rb, rm] = [$state.snapshot(a), $state.snapshot(b), mode];
    if (withWorktree) {
      void revision;
    }
    const asked = JSON.stringify([ra, rb, rm]);
    const again = asked === lastAsked;
    lastAsked = asked;
    loading = !again;
    error = null;
    let stale = false;
    repoProgress.activity("Comparing revisions…", () => compare(repoId, ra, rb, rm)).then(
      (c) => {
        if (stale) {
          return;
        }
        loading = false;
        compared = { c, a: ra, b: rb };
        const shown = untrack(() => file);
        if (!shown || !c.files.some((f) => f.path === shown)) {
          const first = untrack(() => visibleFiles([list])[0]?.path ?? c.files[0]?.path ?? null);
          file = c.files.length <= OPEN_ALL ? first : null;
        }
      },
      (err) => {
        if (!stale) {
          loading = false;
          compared = null;
          error = String(err);
        }
      },
    );
    return () => {
      stale = true;
    };
  });

  // "Merging would conflict": only when B is a branch about to come into the current one.
  $effect(() => {
    conflicts = null;
    const branch = currentBranch;
    const id = repoId;
    if (!branch || a.kind !== "rev" || b.kind !== "rev" || a.rev !== branch || b.rev === branch) {
      return;
    }
    const aRev = a.rev;
    const target = b.rev;
    let stale = false;
    repoProgress.activity("Checking merge conflicts…", () => predictMerge(id, target)).then(
      (files) => {
        if (!stale && repoId === id && a.kind === "rev" && a.rev === aRev && b.kind === "rev" && b.rev === target) {
          conflicts = files;
        }
      },
      (err) => {
        if (!stale) {
          console.error("merge prediction:", err);
        }
      },
    );
    return () => {
      stale = true;
    };
  });

  const VIEWS: readonly ChangesView[] = ["list", "tree"];
  const view = $derived<ChangesView>(prefs.changesView === "list" ? "list" : "tree");
  const filter = new ChangesFilter();
  let changesBar = $state<ReturnType<typeof ChangesBar> | null>(null);
  const entries = $derived(result ? revisionEntries(result.files) : []);
  const chips = $derived(chipCounts({ entries }, true));
  const list = $derived(
    revisionList(entries, { view, query: filter.query, exts: filter.exts, stats, folds: filter.folds, folded: entries.length > OPEN_ALL }),
  );
  const total = $derived.by(() => {
    let [added, removed] = [0, 0];
    for (const s of stats.values()) {
      if (!s.eolOnly) {
        added += s.added;
        removed += s.removed;
      }
    }
    return { added, removed };
  });

  $effect(() => {
    const points = compared && compared.c.files.length <= STATS_MAX ? fileSides(compared.c, compared.a, compared.b) : null;
    if (!points) {
      stats = new Map();
      return;
    }
    let stale = false;
    compareStats(repoId, points.from, points.to).then(
      (s) => {
        if (!stale) {
          stats = new Map(s.map((x) => [x.path, x]));
        }
      },
      (err) => {
        if (!stale) {
          stats = new Map();
          console.error("Line counts of the comparison:", err);
        }
      },
    );
    return () => {
      stale = true;
    };
  });
  const sides = $derived(compared ? fileSides(compared.c, compared.a, compared.b) : null);
  const merged = $derived(!!result && result.mode === "brings" && result.files.length === 0 && result.onlyB.count === 0);
  const noBase = $derived(!!result && mode === "brings" && result.base === null);
  const forcedSnapshot = $derived(!!result && mode === "brings" && result.mode === "snapshot" && a.kind === "worktree");

  let fileMenu = $state<{ x: number; y: number; items: MenuItem[] } | null>(null);

  function openFileMenu(event: MouseEvent, path: string) {
    if (!root) {
      return;
    }
    event.preventDefault();
    const fail = (m: string) => (onlaunchfail ? onlaunchfail(m) : console.error(m));
    fileMenu = { x: event.clientX, y: event.clientY, items: launchItems(root, path, fail) };
  }

  function swap() {
    [a, b] = [b, a];
  }

  function onKeydown(e: KeyboardEvent) {
    if (suspended) {
      return;
    }
    if (isFindKey(e)) {
      e.preventDefault();
      changesBar?.focus();
      return;
    }
    if (e.key === "Escape" && !inTextField(e.target)) {
      e.preventDefault();
      if (fileMenu) {
        fileMenu = null;
        return;
      }
      onclose();
    }
  }

  const sideName = (p: ComparePoint) => pointLabel(p);
  const n = (x: number) => x.toLocaleString("en-US");
</script>

<svelte:window onkeydown={onKeydown} />

<section class="compare" aria-label="Compare">
  <div class="bar">
    <RefPicker side="A" value={a} {...refs} onopen={readRefs} onpick={(p) => (a = p)} />
    <button type="button" class="sm" title="Swap A and B" aria-label="Swap A and B" onclick={swap}><Icon name="swap" /></button>
    <RefPicker side="B" value={b} {...refs} onopen={readRefs} onpick={(p) => (b = p)} />
    <span class="seg" role="radiogroup" aria-label="Compare mode">
      <button
        type="button"
        role="radio"
        aria-checked={mode === "brings"}
        class="xs"
        class:on={mode === "brings"}
        title="B against where A and B split: what merging B would bring"
        onclick={() => (mode = "brings")}>What B brings</button
      >
      <button
        type="button"
        role="radio"
        aria-checked={mode === "snapshot"}
        class="xs"
        class:on={mode === "snapshot"}
        title="The two snapshots against each other, changes on both sides included"
        onclick={() => (mode = "snapshot")}>Snapshot difference</button
      >
    </span>
    {#if conflicts}
      <span class="pred" class:bad={conflicts.length > 0} role="status">
        {#if conflicts.length}
          Merging {sideName(b)} would conflict in {conflicts.length} {conflicts.length === 1 ? "file" : "files"}
        {:else}
          {sideName(b)} merges cleanly
        {/if}
      </span>
    {/if}
    <span class="sp"></span>
    <button type="button" class="sm" onclick={onclose}><span class="run">Close <span class="k">Esc</span></span></button>
  </div>

  {#if loading && !result}
    <p class="note"><LoadingBar label="Comparing…" /></p>
  {/if}
  {#if error}
    <p class="note bad" role="alert">{error}</p>
  {/if}

  {#if result}
    {#if merged}
      <div class="info" role="status">
        <b>{sideName(b)} brings nothing: it's fully merged into {sideName(a)}.</b>
        <button type="button" class="sm" onclick={() => (mode = "snapshot")}>Show the snapshot difference</button>
      </div>
    {:else if noBase}
      <div class="info warn" role="status"><b>These two have no commit in common.</b> Showing the snapshot difference.</div>
    {:else if forcedSnapshot}
      <div class="info" role="status">The working copy on the A side has no history: showing the snapshot difference.</div>
    {/if}

    <div class="body" class:loading>
      <div class="col commits" role="region" aria-label="Commits">
        {#each [{ tag: "B", list: result.onlyB, other: a }, { tag: "A", list: result.onlyA, other: b }] as side (side.tag)}
          <h3 class="sub">Only in {side.tag} · {n(side.list.count)}</h3>
          {#if side.list.count === 0}
            <p class="none">Nothing: {sideName(side.tag === "B" ? b : a)} has no commits {sideName(side.other)} lacks.</p>
          {:else}
            <ul aria-label="Only in {side.tag}">
              {#each side.list.commits as c (c.id)}
                <li title="{c.shortId} · {c.author} · {fullDate(c.time)}">
                  <span class="ab {side.tag.toLowerCase()}">{side.tag}</span>
                  <span class="s">{c.subject}</span>
                  <span class="who">{age(c.time)}</span>
                </li>
              {/each}
              {#if side.list.count > side.list.commits.length}
                <li class="more">+ {n(side.list.count - side.list.commits.length)} older</li>
              {/if}
            </ul>
          {/if}
        {/each}
      </div>

      <div class="col files" role="region" aria-label="Files">
        <ChangesBar bind:this={changesBar} {filter} {view} {chips} views={VIEWS} label="File list" onview={setChangesView} />
        <h3 class="grp">
          {#if filter.active}<span class="filtered">{n(list.paths.length)} / {plural(list.total, "file")}</span>{:else}{plural(list.total, "file")}{/if}
          <LineStat {...total} />
        </h3>
        <RevisionFiles
          {list}
          {stats}
          current={file}
          picked={[]}
          findQuery={null}
          words={filter.query.words}
          label="Changed files"
          onfile={(_, path) => (file = path)}
          onfolder={(_, row) => filter.setFold(row.key, !row.open)}
          onmenu={openFileMenu}
          onclearfilter={() => filter.clear()}
        />
      </div>

      <div class="col viewer" role="region" aria-label="File">
        {#if file && sides && compared}
          {@const s = sides}
          {@const path = file}
          {@const points = compared}
          <DiffBar {path} {text} {split}>
            {#snippet actions()}
              {#if points.b.kind === "rev"}
                {@const takeFrom = points.b.rev}
                <button
                  type="button"
                  class="sm"
                  disabled={busy}
                  title="Make the working copy's {path} what it is in {takeFrom}, staged (Ctrl+Z undoes it)"
                  onclick={() => ontake(takeFrom, path)}>Take B's version</button
                >
              {/if}
            {/snippet}
          </DiffBar>
          <div class="view">
            <FileDiffPane
              bind:split
              bind:text
              {repoId}
              {path}
              version={JSON.stringify(s)}
              bust={withWorktree ? revision : null}
              load={(ws) => compareFileDiff(repoId, s.from, s.to, path, ws)}
              loadUnity={() => compareUnityDiff(repoId, s.from, s.to, path)}
              before={{ label: `A · ${points.c.mode === "brings" ? "where they split" : sideName(points.a)}`, at: imageAt(s.from) }}
              after={{ label: `B · ${sideName(points.b)}`, at: imageAt(s.to) }}
            />
          </div>
        {:else}
          <p class="note">Pick a file to see it on both sides.</p>
        {/if}
      </div>
    </div>
  {/if}
</section>

{#if fileMenu}
  <ContextMenu x={fileMenu.x} y={fileMenu.y} items={fileMenu.items} onclose={() => (fileMenu = null)} />
{/if}

<style>
  .compare {
    display: flex;
    flex-direction: column;
    min-height: 0;
    height: 100%;
    background: var(--bg);
  }
  .bar {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
    padding: 6px 10px;
    border-bottom: 1px solid var(--line);
    background: var(--panel);
  }
  .sp {
    flex: 1;
  }
  .pred {
    font-size: 11.5px;
    color: var(--add-ink);
  }
  .pred.bad {
    color: var(--warn-ink);
  }
  .k {
    font: 600 9.5px var(--mono);
    border: 1px solid var(--line);
    border-radius: 3px;
    padding: 0 3px;
    color: var(--muted);
  }
  .info {
    display: flex;
    gap: 10px;
    align-items: center;
    margin: 8px 10px 0;
    padding: 6px 10px;
    border-radius: 5px;
    background: var(--hover);
    color: var(--muted);
    font-size: 12px;
  }
  .info b {
    color: var(--fg);
  }
  .info.warn {
    background: var(--warn);
    color: var(--warn-ink);
  }
  .note {
    padding: 10px 12px;
    color: var(--muted);
  }
  .bad {
    color: var(--bad-ink);
  }
  .body {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: minmax(180px, 260px) minmax(200px, 1fr) minmax(240px, 1.3fr);
  }
  .body.loading {
    opacity: 0.6;
  }
  .col {
    min-height: 0;
    min-width: 0;
    display: flex;
    flex-direction: column;
    overflow: hidden;
  }
  .col + .col {
    border-left: 1px solid var(--line);
  }
  @media (max-width: 720px) {
    .body {
      grid-template-columns: minmax(0, 1fr);
      grid-auto-rows: minmax(140px, 1fr);
      overflow-y: auto;
    }
    .col + .col {
      border-left: none;
      border-top: 1px solid var(--line);
    }
  }
  .commits {
    overflow-y: auto;
  }
  .sub {
    display: flex;
    gap: 8px;
    align-items: center;
    margin: 0;
    padding: 8px 10px 4px;
    font: 600 10px var(--mono);
    text-transform: uppercase;
    letter-spacing: 0.05em;
    color: var(--muted);
  }
  .commits ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .commits li {
    display: grid;
    grid-template-columns: 16px minmax(0, 1fr) auto;
    gap: 6px;
    align-items: center;
    padding: 1px 10px;
    font-size: 12px;
  }
  .commits .s {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .who {
    font: 10.5px var(--mono);
    color: var(--muted);
  }
  .none,
  .more {
    margin: 0;
    padding: 2px 10px 6px;
    color: var(--muted);
    font-size: 11.5px;
  }
  .ab {
    display: inline-grid;
    place-items: center;
    width: 13px;
    height: 13px;
    border-radius: 3px;
    font: 800 8px var(--mono);
  }
  .ab.a {
    background: var(--yours);
    color: var(--on-l0);
  }
  .ab.b {
    background: var(--theirs);
    color: var(--on-l1);
  }
  .files h3 {
    flex: none;
    margin-block-start: 0;
  }
  .filtered {
    color: var(--l0);
  }
  .view {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }
  .view > :global(*) {
    flex: 1;
    min-height: 0;
  }
</style>
