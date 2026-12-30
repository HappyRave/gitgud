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
    type LibraryRepo,
  } from "$lib/api";
  import type { Library } from "$lib/library/library.svelte";
  import { grouped as groupedMenu, menuPosition, menuUnder, type OpenMenu } from "$lib/menu";
  import ContextMenu from "$lib/components/chrome/ContextMenu.svelte";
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
  import { filterAndGroupRepos, type LibrarySelection } from "$lib/library/filter";

  let {
    active = true,
    suspended = false,
    library,
    git,
  }: {
    active?: boolean;
    suspended?: boolean;
    library: Library;
    git: ReturnType<typeof gitInfo>;
  } = $props();

  const folders = $derived(library.snapshot.folders);
  const repos = $derived(library.snapshot.repos);
  const undoAction = $derived(library.snapshot.undoAction);

  let selection = $state<LibrarySelection>({ kind: "smart", filter: "all" });
  let query = $state("");
  let filterInput = $state<HTMLInputElement | null>(null);
  let expandedGroups = new SvelteSet<string>();
  let selectedRepoId = $state<string | null>(null);
  let draft = $state<FolderDraft | null>(null);
  let dragItem = $state<DragItem | null>(null);
  let menu = $state<OpenMenu | null>(null);
  const jobs = new Shown(() => stripView(jobCenter.jobs, null));

  const grouped = $derived(filterAndGroupRepos(folders, repos, selection, query, expandedGroups));

  $effect(() => {
    if (grouped.flat.length === 0) {
      selectedRepoId = null;
    } else if (!selectedRepoId || !grouped.flat.some((r) => r.id === selectedRepoId)) {
      selectedRepoId = grouped.flat[0].id;
    }
  });

  $effect(() => {
    if (active) {
      void library.readMissing(grouped.flat);
    }
  });

  const addHere = () => library.add(selection.kind === "folder" ? selection.folderId : null);

  function commitDraft() {
    const d = draft;
    draft = null;
    const name = d?.value.trim();
    if (d && name) {
      library.change(() => (d.kind === "create" ? libraryCreateFolder(name, d.parentId) : libraryRenameFolder(d.id, name)));
    }
  }

  function openFolderMenu(event: MouseEvent, folderId: string, folderName: string) {
    event.preventDefault();
    menu = {
      ...menuPosition(event),
      title: folderName,
      items: groupedMenu(
        [
          { label: "Rescan…", why: library.scanning ? "a scan is running" : null, run: () => library.rescan(folderId) },
          { label: "New subfolder…", run: () => (draft = { kind: "create", parentId: folderId, value: "" }) },
          { label: "Rename", hint: "F2", run: () => (draft = { kind: "rename", id: folderId, value: folderName }) },
        ],
        [{ label: "Delete folder", danger: true, run: () => library.change(() => libraryDeleteFolder(folderId)) }],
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
        missing
          ? [{ label: "Locate…", run: () => library.locate(id) }]
          : [{ label: "Open in tab", hint: "Enter", run: () => library.open(path) }],
        missing ? [] : launchItems(path, null, library.report),
        [{ label: pinned ? "Unpin" : "Pin to top", run: () => library.change(() => libraryPinRepo(id, !pinned)) }],
        [{ label: "Remove from gitgud", hint: "Del", danger: true, run: () => library.change(() => libraryRemoveRepo(id)) }],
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

  function onKeydown(event: KeyboardEvent) {
    if (event.defaultPrevented || !active || suspended || draft || menu || more) {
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
      library.change(action.kind === "undo" ? libraryUndo : libraryRedo);
    } else if (action.kind === "select") {
      selectedRepoId = action.id;
      tick().then(() => mainEl?.querySelector(".lr.sel")?.scrollIntoView?.({ block: "nearest" }));
    } else if (action.kind === "open") {
      library.open(action.path);
    } else if (action.kind === "remove") {
      const id = action.id;
      library.change(() => libraryRemoveRepo(id));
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
      library.change(() => libraryMoveRepo(dragged.id, folderId, 0));
    } else if (dragged.id !== folderId) {
      library.change(() => libraryMoveFolder(dragged.id, folderId, 0));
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
    class:drawered={narrow}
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
      library={library.snapshot}
      bind:selection
      bind:draft
      bind:dragItem
      bind:el={libSideEl}
      oncommitdraft={commitDraft}
      ondrop={handleDrop}
      ondeletefolder={(id) => library.change(() => libraryDeleteFolder(id))}
      onfoldermenu={openFolderMenu}
    />

    <Splitter
      orientation="vertical"
      label="Resize library sidebar"
      class="side-split"
      measure={measuredLibSideW}
      onmove={(from, d) => setPaneSize("librarySidebarWidth", clampLibSidebar(from + d))}
      onreset={() => setPaneSize("librarySidebarWidth", null)}
    />

    {#if library.ready && repos.length === 0}
      <section class="main" aria-label="Repositories" bind:this={mainEl}>
        <EmptyLibrary
          {active}
          unreadable={!!library.unreadable}
          scanning={library.scanning}
          onadd={(entries) => library.change(() => libraryAddRepos(entries))}
          onopen={addHere}
          onscan={() => library.scan()}
          onclone={() => library.openClone()}
          onerror={library.report}
        />
      </section>
    {:else}
      <section class="main" aria-label="Repositories" bind:this={mainEl}>
        <header class="top">
          <button
            type="button"
            class="sidebtn tuck"
            class:tucked={!narrow}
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
              placeholder="Filter {plural(repos.length, 'repo')} · name, path, branch, host · or start typing"
            />
            {#if query}
              <button type="button" class="bare ab" aria-label="Clear filter" onclick={() => (query = "")}><Icon name="close" /></button>
            {:else if grouped.flat.length > 0}
              <span class="ab hint tuck" class:tucked={narrow}>Enter opens in a tab</span>
            {/if}
          </div>
          <button
            type="button"
            disabled={library.fetching || grouped.flat.every((r) => r.cached?.missing)}
            title="Fetch all currently shown repositories"
            onclick={() => library.fetch(grouped.flat.filter((r) => !r.cached?.missing).map((r) => r.path))}
          >
            <Icon name="kDown" /><span class="lbl tuck" class:tucked={narrow}>Fetch visible</span>
          </button>
          <button type="button" aria-label="Open repository…" title="Add a repository" onclick={addHere}>
            <Icon name="add" /><span class="lbl tuck" class:tucked={narrow}>Add repo</span>
          </button>
          <button type="button" class="tuck" class:tucked={narrow} disabled={library.scanning} onclick={() => library.scan()}
            >{library.scanning ? "Scanning…" : "Scan a folder…"}</button
          >
          <button type="button" class="tuck" class:tucked={narrow} onclick={() => library.openClone()}>Clone…</button>
          <button type="button" class="tuck" class:tucked={!narrow} aria-label="More" title="Scan a folder, clone" onclick={(e) => (more = menuUnder(e))}
            ><Icon name="more" /></button
          >
          <button
            type="button"
            disabled={!undoAction}
            title={undoAction ? `Undo: ${undoAction} (Ctrl+Z)` : "Nothing to undo in Library"}
            aria-label={undoAction ? `Undo ${undoAction}` : "Undo library change"}
            onclick={() => library.change(libraryUndo)}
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
          {#if library.ready && grouped.groups.length === 0}
            <div class="empty ab">No repositories match this filter.</div>
          {:else}
            {#each grouped.groups as group (group.id)}
              {@const groupFolder = folders.find((f) => f.id === group.folderId)}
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
                  isOpen={library.tabs.has(repo.path)}
                  onselect={() => (selectedRepoId = repo.id)}
                  onopen={() => library.open(repo.path)}
                  onmenu={(e) => openRepoMenu(e, repo)}
                  onpin={() => library.change(() => libraryPinRepo(repo.id, !repo.pinned))}
                  onlocate={() => library.locate(repo.id)}
                  onremove={() => library.change(() => libraryRemoveRepo(repo.id))}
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
  <div class="slot">
  <footer class="strip">
    {#if !jobs.value}
      <JobsButton />
    {/if}
    {#if jobs.value}
      <JobIndicator view={jobs.value} />
      {#if library.busy}
        <span class="chip-busy">· {library.busy}</span>
      {/if}
    {:else if library.busy}
      <LoadingBar label={library.busy} />
    {:else}
      <span>
        {repos.length} {repos.length === 1 ? "repository" : "repositories"} · status local only, refreshed for visible rows
      </span>
    {/if}
    <span class="sp"></span>
    {#if active}
      {#await git catch err}
        <span role="alert" class="bad">{err}</span>
      {/await}
      <AppStatsBar repos={repos.map((r) => ({ root: r.path, name: r.name }))} all tucked={narrow} onactivity={library.activity} />
    {/if}
  </footer>
  </div>
</main>

{#if menu}
  <ContextMenu {...menu} onclose={() => (menu = null)} />
{/if}
{#if more}
  <ContextMenu
    x={more.x}
    y={more.y}
    items={[
      { label: "Scan a folder…", disabled: library.scanning, run: () => library.scan() },
      { label: "Clone…", run: () => library.openClone() },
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
    container-type: inline-size;
  }
  @container (max-width: 559px) {
    .hint {
      display: none;
    }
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
  .slot {
    position: relative;
    flex: none;
    z-index: var(--z-strip);
    container-type: inline-size;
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
  .top > .tucked {
    margin-right: -6px;
  }
  .hint.tucked {
    margin-left: -6px;
  }
  .lbl.tucked {
    margin-left: -5px;
  }
  .narrow .strip > :global(.stats) {
    margin-left: -14px;
  }
  .sidebtn.on {
    background: var(--sel);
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
</style>
