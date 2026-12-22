<script lang="ts">
  import { tick } from "svelte";
  import { SvelteSet } from "svelte/reactivity";
  import { launchItems } from "$lib/launch";
  import {
    gitInfo,
    libraryAddRepos,
    libraryCreateFolder,
    libraryDeleteFolder,
    libraryMoveFolder,
    libraryMoveRepo,
    libraryPinRepo,
    libraryRedo,
    libraryRemoveRepo,
    libraryRenameFolder,
    libraryUndo,
    type FetchManyProgress,
    type LibraryRepo,
    type LibrarySnapshot,
  } from "$lib/api";
  import ContextMenu, { grouped as groupedMenu, menuPosition, type OpenMenu } from "$lib/components/chrome/ContextMenu.svelte";
  import EmptyLibrary from "$lib/components/library/EmptyLibrary.svelte";
  import Icon from "$lib/components/chrome/Icon.svelte";
  import LibraryRow from "$lib/components/library/LibraryRow.svelte";
  import LibrarySidebar, { type DragItem, type FolderDraft } from "$lib/components/library/LibrarySidebar.svelte";
  import Splitter from "$lib/components/chrome/Splitter.svelte";
  import AppStatsBar from "$lib/components/chrome/AppStatsBar.svelte";
  import LoadingBar from "$lib/components/chrome/LoadingBar.svelte";
  import JobIndicator from "$lib/components/jobs/JobIndicator.svelte";
  import JobsButton from "$lib/components/jobs/JobsButton.svelte";
  import JobsDrawer from "$lib/components/jobs/JobsDrawer.svelte";
  import { jobCenter } from "$lib/jobs/center.svelte";
  import { Shown } from "$lib/jobs/shown.svelte";
  import { stripView } from "$lib/jobs/strip";
  import { libraryKey } from "$lib/library/keys";
  import { LayoutMorph } from "$lib/layoutMorph";
  import { morphOnChange } from "$lib/morphOnChange.svelte";
  import { prefs, setPaneSize } from "$lib/prefs.svelte";
  import { FOLD_MS, reducedMotion } from "$lib/motion";
  import { fade } from "svelte/transition";
  import { plural } from "$lib/text";
  import { windowSize } from "$lib/windowSize.svelte";
  import { filterAndGroupRepos, pathKey, type LibrarySelection } from "$lib/library/filter";

  let {
    active = true,
    suspended = false,
    ready = true,
    unreadable = false,
    library,
    openPaths,
    git,
    fetchingMany = null,
    libBusy = null,
    scanning = false,
    onlibactivity,
    onopen,
    onadd,
    onscan,
    onrescan,
    onclone,
    onlocate,
    onfetchvisible,
    onlibrarychange,
    onrefreshsummaries,
    onerror,
  }: {
    active?: boolean;
    suspended?: boolean;
    /** The Library was read: before that, none listed isn't an empty one. */
    ready?: boolean;
    /** Its file can't be read. */
    unreadable?: boolean;
    library: LibrarySnapshot;
    openPaths: ReadonlySet<string>;
    git: ReturnType<typeof gitInfo>;
    fetchingMany?: FetchManyProgress | null;
    libBusy?: string | null;
    scanning?: boolean;
    onlibactivity?: <T>(label: string, run: () => Promise<T>) => Promise<T>;
    onopen: (path: string) => void;
    onadd: (folderId?: string | null) => void;
    onscan: () => void;
    /** Rescan the disk folder behind Library folder `folderId` (new repos, repos gone from disk). */
    onrescan: (folderId: string) => void;
    onclone: () => void;
    onlocate: (id: string) => void;
    onfetchvisible: (paths: string[]) => void;
    onlibrarychange: (snap: LibrarySnapshot) => void;
    onrefreshsummaries: (paths: string[]) => Promise<boolean> | boolean | void;
    onerror: (err: unknown) => void;
  } = $props();

  let selection = $state<LibrarySelection>({ kind: "smart", filter: "all" });
  let query = $state("");
  let filterInput = $state<HTMLInputElement | null>(null);
  let expandedGroups = new SvelteSet<string>();
  let selectedRepoId = $state<string | null>(null);
  let draft = $state<FolderDraft | null>(null);
  let dragItem = $state<DragItem | null>(null);
  let menu = $state<OpenMenu | null>(null);
  const refreshedOnce = new Set<string>();
  const refreshingSet = new Set<string>();
  const jobs = new Shown(() => stripView(jobCenter.jobs, null));

  const grouped = $derived(filterAndGroupRepos(library.folders, library.repos, selection, query, expandedGroups));

  $effect(() => {
    if (grouped.flat.length === 0) {
      selectedRepoId = null;
    } else if (!selectedRepoId || !grouped.flat.some((r) => r.id === selectedRepoId)) {
      selectedRepoId = grouped.flat[0].id;
    }
  });

  $effect(() => {
    const valid = new Set(library.repos.map((r) => pathKey(r.path)));
    for (const p of refreshedOnce) {
      if (!valid.has(p)) {
        refreshedOnce.delete(p);
      }
    }
  });

  $effect(() => {
    if (!active) {
      return;
    }
    const stale = grouped.flat
      .filter((r) => {
        const k = pathKey(r.path);
        return !r.cached && !refreshedOnce.has(k) && !refreshingSet.has(k);
      })
      .slice(0, 30)
      .map((r) => r.path);
    if (stale.length > 0) {
      for (const p of stale) {
        refreshingSet.add(pathKey(p));
      }
      Promise.resolve(onrefreshsummaries(stale))
        .then((ok) => {
          if (ok !== false) {
            for (const p of stale) {
              refreshedOnce.add(pathKey(p));
            }
          }
        })
        .finally(() => {
          for (const p of stale) {
            refreshingSet.delete(pathKey(p));
          }
        });
    }
  });

  async function mutate(run: () => Promise<LibrarySnapshot>) {
    try {
      onlibrarychange(await run());
    } catch (err) {
      onerror(err);
    }
  }

  async function commitDraft() {
    const d = draft;
    draft = null;
    const name = d?.value.trim();
    if (!d || !name) {
      return;
    }
    await mutate(() => (d.kind === "create" ? libraryCreateFolder(name, d.parentId) : libraryRenameFolder(d.id, name)));
  }

  function openFolderMenu(event: MouseEvent, folderId: string, folderName: string) {
    event.preventDefault();
    menu = {
      ...menuPosition(event),
      title: folderName,
      items: groupedMenu(
        [
          { label: "Rescan…", why: scanning ? "a scan is running" : null, run: () => onrescan(folderId) },
          { label: "New subfolder…", run: () => (draft = { kind: "create", parentId: folderId, value: "" }) },
          { label: "Rename", hint: "F2", run: () => (draft = { kind: "rename", id: folderId, value: folderName }) },
        ],
        [{ label: "Delete folder", danger: true, run: () => mutate(() => libraryDeleteFolder(folderId)) }],
      ),
    };
  }

  function openRepoMenu(event: MouseEvent, repo: LibraryRepo) {
    event.preventDefault();
    const { id, path, pinned } = repo;
    const missing = repo.cached?.missing ?? false;
    menu = {
      ...menuPosition(event),
      title: repo.name,
      items: groupedMenu(
        missing ? [{ label: "Locate…", run: () => onlocate(id) }] : [{ label: "Open in tab", hint: "Enter", run: () => onopen(path) }],
        missing ? [] : launchItems(path, null, onerror),
        [{ label: pinned ? "Unpin" : "Pin to top", run: () => mutate(() => libraryPinRepo(id, !pinned)) }],
        [{ label: "Remove from gitgud", hint: "Del", danger: true, run: () => mutate(() => libraryRemoveRepo(id)) }],
      ),
    };
  }

  const keyRows = $derived(grouped.flat.map((r) => ({ id: r.id, path: r.path, missing: r.cached?.missing ?? false })));

  /** A narrow window's sidebar drawer (R14). */
  let sideOpen = $state(false);
  let more = $state<{ x: number; y: number } | null>(null);

  $effect(() => {
    void selection;
    sideOpen = false;
  });

  function openMore(event: MouseEvent) {
    const r = (event.currentTarget as HTMLElement).getBoundingClientRect();
    more = { x: r.left, y: r.bottom + 2 };
  }

  function onKeydown(event: KeyboardEvent) {
    if (!active || suspended || draft || menu || more) {
      return;
    }
    if (event.key === "Escape" && sideOpen) {
      sideOpen = false;
      return;
    }
    const action = libraryKey(event, { rows: keyRows, selectedId: selectedRepoId, filterInput, query });
    if (!action) {
      return;
    }
    if (action.kind === "focusFilter") {
      // The typed character must still land in the filter box.
      filterInput?.focus();
      tick().then(() => {
        if (filterInput && document.activeElement !== filterInput) {
          filterInput.focus();
        }
      });
      return;
    }
    event.preventDefault();
    if (action.kind === "undo" || action.kind === "redo") {
      mutate(action.kind === "undo" ? libraryUndo : libraryRedo);
    } else if (action.kind === "select") {
      selectedRepoId = action.id;
      tick().then(() => mainEl?.querySelector(".lr.sel")?.scrollIntoView?.({ block: "nearest" }));
    } else if (action.kind === "open") {
      onopen(action.path);
    } else if (action.kind === "remove") {
      const id = action.id;
      mutate(() => libraryRemoveRepo(id));
    } else {
      query = "";
      filterInput?.blur();
    }
  }

  function handleDrop(folderId: string | null) {
    const dragged = dragItem;
    dragItem = null;
    if (!dragged) {
      return;
    }
    if (dragged.kind === "repo") {
      mutate(() => libraryMoveRepo(dragged.id, folderId, 0));
    } else if (dragged.id !== folderId) {
      mutate(() => libraryMoveFolder(dragged.id, folderId, 0));
    }
  }

  let libBody = $state<HTMLElement | null>(null);
  let libSideEl = $state<HTMLElement | null>(null);
  let mainEl = $state<HTMLElement | null>(null);

  const narrow = $derived(windowSize.width < 640);
  $effect(() => {
    if (!narrow) {
      sideOpen = false;
    }
  });
  morphOnChange(
    new LayoutMorph({
      container: () => libBody,
      items: () => [...(libSideEl ? [{ el: libSideEl, off: "left" as const }] : []), ...(mainEl ? [{ el: mainEl }] : [])],
      hide: () => [...(libBody?.querySelectorAll<HTMLElement>(":scope > .splitter") ?? [])],
    }),
    () => narrow,
  );
  let dragStartSideW = 230;

  function measuredLibSideW(): number {
    return prefs.panes.librarySidebarWidth ?? (Math.round(libSideEl?.getBoundingClientRect().width || 0) || 230);
  }

  function clampLibSidebar(w: number): number {
    const maxW = Math.min(420, Math.max(160, (libBody?.clientWidth || 1200) - 360));
    return Math.max(160, Math.min(maxW, Math.round(w)));
  }
</script>

<svelte:window onkeydown={onKeydown} />

<main class="app lib" class:narrow>
  <div
    class="body"
    bind:this={libBody}
    class:side-open={sideOpen}
    style:--lib-side-w={prefs.panes.librarySidebarWidth != null ? `${prefs.panes.librarySidebarWidth}px` : undefined}
  >
    {#if sideOpen}
      <button
        class="bare scrim"
        aria-label="Close sidebar"
        tabindex="-1"
        onclick={() => (sideOpen = false)}
        transition:fade={{ duration: reducedMotion() ? 0 : FOLD_MS }}
      ></button>
    {/if}
    <LibrarySidebar
      {library}
      bind:selection
      bind:draft
      bind:dragItem
      bind:el={libSideEl}
      oncommitdraft={commitDraft}
      ondrop={handleDrop}
      ondeletefolder={(id) => mutate(() => libraryDeleteFolder(id))}
      onfoldermenu={openFolderMenu}
    />

    <Splitter
      orientation="vertical"
      label="Resize library sidebar"
      class="side-split"
      onstart={() => (dragStartSideW = measuredLibSideW())}
      ondrag={(d) => setPaneSize("librarySidebarWidth", clampLibSidebar(dragStartSideW + d))}
      onstep={(d) => setPaneSize("librarySidebarWidth", clampLibSidebar(measuredLibSideW() + d))}
      onreset={() => setPaneSize("librarySidebarWidth", null)}
    />

    {#if ready && library.repos.length === 0}
      <section class="main" aria-label="Repositories" bind:this={mainEl}>
        <EmptyLibrary
          {active}
          {unreadable}
          {scanning}
          onadd={(entries) => mutate(() => libraryAddRepos(entries))}
          onopen={() => onadd(selection.kind === "folder" ? selection.folderId : null)}
          {onscan}
          {onclone}
          {onerror}
        />
      </section>
    {:else}
      <section class="main" aria-label="Repositories" bind:this={mainEl}>
        <header class="top">
          <button
            type="button"
            class="sidebtn"
            class:on={sideOpen}
            aria-label="Folders and filters"
            aria-expanded={sideOpen}
            onclick={() => (sideOpen = !sideOpen)}><Icon name="sidebar" /></button
          >
          <div class="search">
            <Icon name="search" />
            <input
              bind:this={filterInput}
              type="text"
              bind:value={query}
              aria-label="Filter repositories"
              placeholder="Filter {plural(library.repos.length, 'repo')} · name, path, branch, host · or start typing"
            />
            {#if query}
              <button type="button" class="bare ab" aria-label="Clear filter" onclick={() => (query = "")}><Icon name="close" /></button>
            {:else if grouped.flat.length > 0}
              <span class="ab hint">Enter opens in a tab</span>
            {/if}
          </div>
          <button
            type="button"
            disabled={!!fetchingMany || grouped.flat.every((r) => r.cached?.missing)}
            title="Fetch all currently shown repositories"
            onclick={() => onfetchvisible(grouped.flat.filter((r) => !r.cached?.missing).map((r) => r.path))}
          >
            <Icon name="kDown" /><span class="lbl">Fetch visible</span>
          </button>
          <button type="button" aria-label="Open repository…" title="Add a repository" onclick={() => onadd(selection.kind === "folder" ? selection.folderId : null)}>
            <Icon name="add" /><span class="lbl">Add repo</span>
          </button>
          <button type="button" class="wide-act" disabled={scanning} onclick={onscan}>{scanning ? "Scanning…" : "Scan a folder…"}</button>
          <button type="button" class="wide-act" onclick={onclone}>Clone…</button>
          <button type="button" class="more" aria-label="More" title="Scan a folder, clone" onclick={openMore}><Icon name="more" /></button>
          <button
            type="button"
            disabled={!library.undoAction}
            title={library.undoAction ? `Undo: ${library.undoAction} (Ctrl+Z)` : "Nothing to undo in Library"}
            aria-label={library.undoAction ? `Undo ${library.undoAction}` : "Undo library change"}
            onclick={() => mutate(libraryUndo)}
          >
            <Icon name="undo" />
          </button>
        </header>

        <div class="hd" aria-hidden="true">
          <span></span>
          <span>Repository</span>
          <span class="col-loc">Location</span>
          <span class="col-branch">Branch</span>
          <span>Changes</span>
          <span><Icon name="kUpDown" /></span>
          <span class="col-meta">Locks</span>
          <span class="col-meta">Active</span>
          <span class="col-meta"></span>
        </div>

        <div class="rows">
          {#if ready && grouped.groups.length === 0}
            <div class="empty ab">No repositories match this filter.</div>
          {:else}
            {#each grouped.groups as group (group.id)}
              {@const groupFolder = library.folders.find((f) => f.id === group.folderId)}
              <div class="gh" role="presentation" oncontextmenu={(e) => groupFolder && openFolderMenu(e, groupFolder.id, groupFolder.name)}>
                <b>{group.label}</b>
                <span class="ab">
                  · {group.repos.length + group.hiddenCount}
                  {#if group.hiddenCount > 0}
                    · {group.repos.length} recent ·
                    <button type="button" class="bare link" onclick={() => expandedGroups.add(group.id)}>show all</button>
                  {/if}
                </span>
              </div>
              {#each group.repos as repo (repo.id)}
                <LibraryRow
                  {repo}
                  selected={selectedRepoId === repo.id}
                  isOpen={openPaths.has(pathKey(repo.path))}
                  onselect={() => (selectedRepoId = repo.id)}
                  onopen={() => onopen(repo.path)}
                  onmenu={(e) => openRepoMenu(e, repo)}
                  onpin={() => mutate(() => libraryPinRepo(repo.id, !repo.pinned))}
                  onlocate={() => onlocate(repo.id)}
                  onremove={() => mutate(() => libraryRemoveRepo(repo.id))}
                  ondragstart={() => (dragItem = { kind: "repo", id: repo.id })}
                  ondragend={() => (dragItem = null)}
                />
              {/each}
            {/each}
          {/if}
        </div>
      </section>
    {/if}
  </div>

  {#if active && jobCenter.open}
    <JobsDrawer />
  {/if}
  <footer class="strip">
    {#if !jobs.value}
      <JobsButton />
    {/if}
    {#if jobs.value}
      <JobIndicator view={jobs.value} />
      {#if libBusy}
        <span class="chip-busy">· {libBusy}</span>
      {/if}
    {:else if libBusy}
      <LoadingBar label={libBusy} />
    {:else}
      <span>
        {library.repos.length} {library.repos.length === 1 ? "repository" : "repositories"} · status local only, refreshed for visible rows
      </span>
    {/if}
    <span class="sp"></span>
    {#if active}
      {#await git catch err}
        <span role="alert" class="bad">{err}</span>
      {/await}
      <AppStatsBar repos={library.repos.map((r) => ({ root: r.path, name: r.name }))} all onactivity={onlibactivity} />
    {/if}
  </footer>
</main>

{#if menu}
  <ContextMenu {...menu} onclose={() => (menu = null)} />
{/if}
{#if more}
  <ContextMenu
    x={more.x}
    y={more.y}
    items={[
      { label: "Scan a folder…", disabled: scanning, run: onscan },
      { label: "Clone…", run: onclone },
    ]}
    onclose={() => (more = null)}
  />
{/if}

<style>
  .app.lib {
    flex: 1;
    min-height: 0;
    height: 100%;
    display: flex;
    flex-direction: column;
    background: var(--bg);
  }
  .body {
    --lib-side-w: 230px;
    position: relative;
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: var(--lib-side-w) 5px minmax(0, 1fr);
  }
  .main {
    /* Every level keeps nine tracks, so the columns ease between them (R15). Widths include each
       cell's 8 px padding. */
    --lib-cols: 20px minmax(188px, 0fr) minmax(148px, 1.2fr) 158px 93px 104px 68px 88px 46px;
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    container-type: inline-size;
    background: var(--panel);
  }
  .top {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 8px 10px;
    border-bottom: 1px solid var(--line);
    background: var(--panel);
  }
  .search {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 6px;
    height: 26px;
    padding: 0 8px;
    border: 1px solid var(--line);
    border-radius: 5px;
    background: var(--bg);
  }
  .search:focus-within {
    border-color: var(--l0);
    background: var(--panel);
  }
  .search input {
    flex: 1;
    min-width: 0;
    border: 0;
    padding: 0;
    background: transparent;
    color: var(--fg);
    font: inherit;
    outline: none;
  }
  .search input:focus {
    background: transparent;
    border: 0;
  }
  .hd {
    display: grid;
    grid-template-columns: var(--lib-cols);
    align-items: center;
    gap: 0;
    min-height: var(--row-h, 24px);
    padding: 4px 12px;
    border-bottom: 1px solid var(--line);
    font: 600 10.5px var(--mono);
    text-transform: uppercase;
    color: var(--muted);
    background: var(--bg);
  }
  .rows {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
  }
  .gh {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 5px 12px;
    background: var(--bg);
    border-bottom: 1px solid var(--line);
    font-size: 11.5px;
  }
  .strip {
    display: flex;
    align-items: center;
    gap: 14px;
    height: 24px;
    padding: 0 10px;
    flex: none;
    background: var(--panel);
    border-top: 1px solid var(--line);
    color: var(--muted);
    font-size: 11.5px;
    white-space: nowrap;
    overflow: hidden;
  }
  .chip-busy {
    color: var(--muted);
    overflow: hidden;
    text-overflow: ellipsis;
  }
  /* R14: columns give way as the list narrows: location, then locks / activity / host, then branch. */
  .main :global(:is(.hd, .lr)) {
    transition: grid-template-columns var(--fold);
  }
  .main :global(:is(.hd, .lr) > *) {
    min-width: 0;
    overflow: hidden;
    transition: opacity var(--fold);
  }
  .main :global(:is(.hd, .lr) > * + *) {
    padding-left: 8px;
  }
  .sidebtn,
  .top .more {
    overflow-x: clip;
    width: 0;
    min-width: 0;
    padding-inline: 0;
    border-inline-width: 0;
    margin-right: -6px;
    opacity: 0;
    visibility: hidden;
    pointer-events: none;
    transition:
      width var(--fold),
      padding var(--fold),
      border-width var(--fold),
      margin var(--fold),
      opacity var(--fold),
      visibility 0s var(--fold),
      translate 0.16s ease-out,
      background-color 80ms,
      color 80ms,
      border-color 80ms;
  }
  .narrow .sidebtn,
  .narrow .top .more {
    width: auto;
    padding-inline: 9px;
    border-inline-width: 1px;
    margin-right: 0;
    opacity: 1;
    visibility: visible;
    pointer-events: auto;
    transition:
      width var(--fold),
      padding var(--fold),
      border-width var(--fold),
      margin var(--fold),
      opacity var(--fold),
      visibility 0s,
      translate 0.16s ease-out,
      background-color 80ms,
      color 80ms,
      border-color 80ms;
  }
  .search > .hint,
  .top .lbl {
    width: auto;
    overflow-x: clip;
    white-space: nowrap;
    opacity: 1;
    visibility: visible;
    transition:
      width var(--fold),
      margin var(--fold),
      opacity var(--fold),
      visibility 0s;
  }
  .narrow .search > .hint {
    width: 0;
    margin-left: -6px;
    opacity: 0;
    visibility: hidden;
    transition:
      width var(--fold),
      margin var(--fold),
      opacity var(--fold),
      visibility 0s var(--fold);
  }
  .narrow .top .lbl {
    width: 0;
    margin-left: -5px;
    opacity: 0;
    visibility: hidden;
    transition:
      width var(--fold),
      margin var(--fold),
      opacity var(--fold),
      visibility 0s var(--fold);
  }
  .top .wide-act {
    width: auto;
    overflow-x: clip;
    opacity: 1;
    visibility: visible;
    transition:
      width var(--fold),
      padding var(--fold),
      border-width var(--fold),
      margin var(--fold),
      opacity var(--fold),
      visibility 0s,
      translate 0.16s ease-out,
      background-color 80ms,
      color 80ms,
      border-color 80ms;
  }
  .narrow .top .wide-act {
    width: 0;
    min-width: 0;
    padding-inline: 0;
    border-inline-width: 0;
    margin-right: -6px;
    opacity: 0;
    visibility: hidden;
    pointer-events: none;
    transition:
      width var(--fold),
      padding var(--fold),
      border-width var(--fold),
      margin var(--fold),
      opacity var(--fold),
      visibility 0s var(--fold),
      translate 0.16s ease-out,
      background-color 80ms,
      color 80ms,
      border-color 80ms;
  }
  .strip > :global(.stats) {
    width: auto;
    overflow-x: clip;
    opacity: 1;
    visibility: visible;
    transition:
      width var(--fold),
      margin var(--fold),
      opacity var(--fold),
      visibility 0s;
  }
  .narrow .strip > :global(.stats) {
    width: 0;
    margin-left: -14px;
    opacity: 0;
    visibility: hidden;
    pointer-events: none;
    transition:
      width var(--fold),
      margin var(--fold),
      opacity var(--fold),
      visibility 0s var(--fold);
  }
  .sidebtn.on {
    background: var(--sel);
  }
  .scrim {
    position: absolute;
    inset: 0;
    z-index: var(--z-drawer-scrim);
    background: var(--scrim-soft);
  }
  @container (max-width: 759px) {
    .hd,
    .rows :global(.lr) {
      --lib-cols: 20px minmax(0px, 1fr) minmax(0px, 0fr) 158px 93px 104px 68px 88px 46px;
    }
    .hd > .col-loc,
    .rows :global(.lr > .col-loc) {
      opacity: 0;
    }
  }
  @container (max-width: 619px) {
    .hd,
    .rows :global(.lr) {
      --lib-cols: 20px minmax(0px, 1fr) minmax(0px, 0fr) 138px 93px 104px 0px 0px 0px;
    }
    .hd > .col-meta,
    .rows :global(.lr > .col-meta) {
      opacity: 0;
    }
  }
  @container (max-width: 459px) {
    .hd,
    .rows :global(.lr) {
      --lib-cols: 20px minmax(0px, 1fr) minmax(0px, 0fr) 0px 78px 88px 0px 0px 0px;
    }
    .hd > .col-branch,
    .rows :global(.lr > .col-branch) {
      opacity: 0;
    }
  }
  .narrow .body {
    grid-template-columns: minmax(0, 1fr);
  }
  .narrow .body > :global(.side-split) {
    display: none;
  }
  .narrow .body > :global(.side) {
    position: absolute;
    top: 0;
    bottom: 0;
    left: 0;
    z-index: var(--z-drawer);
    width: min(280px, calc(100% - 48px));
    box-shadow: var(--shadow-drawer);
    transform: translateX(-105%);
    visibility: hidden;
    transition:
      transform var(--fold),
      visibility 0s var(--fold);
  }
  .narrow .body.side-open > :global(.side) {
    transform: none;
    visibility: visible;
    transition: transform var(--fold);
  }
</style>
