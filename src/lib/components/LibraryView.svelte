<script lang="ts">
  import { tick } from "svelte";
  import { SvelteSet } from "svelte/reactivity";
  import { launchItems } from "$lib/launch";
  import {
    gitInfo,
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
    type LibrarySnapshot,
  } from "$lib/api";
  import ContextMenu, { type MenuItem } from "$lib/components/ContextMenu.svelte";
  import Icon from "$lib/components/Icon.svelte";
  import LibraryRow from "$lib/components/LibraryRow.svelte";
  import LibrarySidebar, { type DragItem, type FolderDraft } from "$lib/components/LibrarySidebar.svelte";
  import Splitter from "$lib/components/Splitter.svelte";
  import AppStatsBar from "$lib/components/AppStatsBar.svelte";
  import LoadingBar from "$lib/components/LoadingBar.svelte";
  import { cloneTask } from "$lib/clone.svelte";
  import { taskFraction, taskText } from "$lib/taskProgress";
  import { repoName } from "$lib/text";
  import { libraryKey } from "$lib/library/keys";
  import { prefs, setPaneSize } from "$lib/prefs.svelte";
  import { LayoutMorph } from "$lib/layoutMorph";
  import { morphOnChange } from "$lib/morphOnChange.svelte";
  import { ReactiveHold } from "$lib/hold.svelte";
  import { FOLD_MS, foldX, reducedMotion } from "$lib/motion";
  import { fade } from "svelte/transition";
  import { windowSize } from "$lib/windowSize.svelte";
  import { filterAndGroupRepos, pathKey, type LibrarySelection } from "$lib/library/filter";

  let {
    active = true,
    suspended = false,
    library,
    openPaths,
    git,
    fetchingMany = null,
    libBusy = null,
    scanning = false,
    onlibactivity,
    oncancelfetchmany,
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
    library: LibrarySnapshot;
    openPaths: ReadonlySet<string>;
    git: ReturnType<typeof gitInfo>;
    fetchingMany?: FetchManyProgress | null;
    libBusy?: string | null;
    scanning?: boolean;
    onlibactivity?: <T>(label: string, run: () => Promise<T>) => Promise<T>;
    oncancelfetchmany?: () => Promise<unknown> | void;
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
    onerror: (msg: string) => void;
  } = $props();

  let selection = $state<LibrarySelection>({ kind: "smart", filter: "all" });
  let query = $state("");
  let filterInput = $state<HTMLInputElement | null>(null);
  let expandedGroups = new SvelteSet<string>();
  let selectedRepoId = $state<string | null>(null);
  let draft = $state<FolderDraft | null>(null);
  let dragItem = $state<DragItem | null>(null);
  let menu = $state<{ x: number; y: number; items: MenuItem[] } | null>(null);
  let cancellingClone = $state(false);
  let cancellingMany = $state(false);
  const refreshedOnce = new Set<string>();
  const refreshingSet = new Set<string>();

  $effect(() => {
    if (!cloneTask.running) {
      cancellingClone = false;
    }
  });

  $effect(() => {
    if (!fetchingMany) {
      cancellingMany = false;
    }
  });

  function cancelCloneRun() {
    if (cancellingClone) {
      return;
    }
    cancellingClone = true;
    cloneTask.cancel().catch((err) => {
      cancellingClone = false;
      onerror(String(err));
    });
  }

  function cancelFetchVisibleRun() {
    if (cancellingMany || !oncancelfetchmany) {
      return;
    }
    cancellingMany = true;
    Promise.resolve(oncancelfetchmany()).catch((err) => {
      cancellingMany = false;
      onerror(String(err));
    });
  }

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
      onerror(String(err));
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
      x: event.clientX,
      y: event.clientY,
      items: [
        { label: "Rescan…", disabled: scanning, run: () => onrescan(folderId) },
        { label: "New subfolder…", run: () => (draft = { kind: "create", parentId: folderId, value: "" }) },
        { label: "Rename", hint: "F2", run: () => (draft = { kind: "rename", id: folderId, value: folderName }) },
        { label: "Delete folder", run: () => mutate(() => libraryDeleteFolder(folderId)) },
      ],
    };
  }

  function openRepoMenu(event: MouseEvent, repoId: string, path: string, pinned: boolean, missing: boolean) {
    event.preventDefault();
    const items: MenuItem[] = [];
    if (!missing) {
      items.push({ label: "Open in tab", hint: "Enter", run: () => onopen(path) });
      items.push(...launchItems(path, null, onerror));
    } else {
      items.push({ label: "Locate…", run: () => onlocate(repoId) });
    }
    items.push({ label: pinned ? "Unpin" : "Pin to top", run: () => mutate(() => libraryPinRepo(repoId, !pinned)) });
    items.push({ label: "Remove from gitgud", hint: "Del", run: () => mutate(() => libraryRemoveRepo(repoId)) });
    menu = { x: event.clientX, y: event.clientY, items };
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

  // R14: a narrow window opens folders and filters as a drawer and folds the header's words; columns
  // give way as the list narrows. R15: with hysteresis, all of it eased.
  let mainW = $state(1000);
  const holds = {
    narrow: new ReactiveHold(640, () => windowSize.width),
    cols1: new ReactiveHold(760, () => mainW),
    cols2: new ReactiveHold(620, () => mainW),
    cols3: new ReactiveHold(460, () => mainW),
  };
  const narrow = $derived(holds.narrow.value);
  const fold1 = $derived(holds.cols1.value);
  const fold2 = $derived(holds.cols2.value);
  const fold3 = $derived(holds.cols3.value);
  const cols = $derived(fold3 ? 3 : fold2 ? 2 : fold1 ? 1 : 0);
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

<main class="app lib">
  <div
    class="body"
    bind:this={libBody}
    class:narrow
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

    <section class="main cols{cols}" aria-label="Repositories" bind:this={mainEl} bind:clientWidth={() => mainW, (w) => w > 0 && (mainW = w)}>
      <header class="top">
        {#if narrow}
          <button
            type="button"
            class="sidebtn"
            class:on={sideOpen}
            aria-label="Folders and filters"
            aria-expanded={sideOpen}
            onclick={() => (sideOpen = !sideOpen)}
            transition:foldX><Icon name="sidebar" /></button
          >
        {/if}
        <div class="search">
          <Icon name="search" />
          <input
            bind:this={filterInput}
            type="text"
            bind:value={query}
            aria-label="Filter repositories"
            placeholder="Filter {library.repos.length} repos · name, path, branch, host · or start typing"
          />
          {#if query}
            <button type="button" class="bare ab" aria-label="Clear filter" onclick={() => (query = "")}><Icon name="close" /></button>
          {:else if grouped.flat.length > 0 && !narrow}
            <span class="ab" transition:foldX>Enter opens in a tab</span>
          {/if}
        </div>
        <button
          type="button"
          disabled={!!fetchingMany || grouped.flat.every((r) => r.cached?.missing)}
          title="Fetch all currently shown repositories"
          onclick={() => onfetchvisible(grouped.flat.filter((r) => !r.cached?.missing).map((r) => r.path))}
        >
          <Icon name="kDown" />{#if !narrow}<span class="lbl" transition:foldX>Fetch visible</span>{/if}
        </button>
        <button type="button" aria-label="Open repository…" title="Add a repository" onclick={() => onadd(selection.kind === "folder" ? selection.folderId : null)}>
          <Icon name="add" />{#if !narrow}<span class="lbl" transition:foldX>Add repo</span>{/if}
        </button>
        {#if !narrow}
          <button type="button" disabled={scanning} onclick={onscan} transition:foldX>{scanning ? "Scanning…" : "Scan a folder…"}</button>
          <button type="button" onclick={onclone} transition:foldX>Clone…</button>
        {:else}
          <button type="button" class="more" aria-label="More" title="Scan a folder, clone" onclick={openMore} transition:foldX><Icon name="more" /></button>
        {/if}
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
        <span>Location</span>
        <span>Branch</span>
        <span>Changes</span>
        <span><Icon name="kUpDown" /></span>
        <span>Locks</span>
        <span>Active</span>
        <span></span>
      </div>

      <div class="rows">
        {#if library.repos.length === 0}
          <div class="start empty">
            <b>gitgud</b>
            <span>Open a repository to see its history and changes.</span>
            <span class="ab">Add a repo, scan a workspace folder, or clone a repository to begin.</span>
          </div>
        {:else if grouped.groups.length === 0}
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
                onmenu={(e) => openRepoMenu(e, repo.id, repo.path, repo.pinned, repo.cached?.missing ?? false)}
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
  </div>

  <footer class="strip" class:narrow>
    {#if cloneTask.running}
      <span class="task" aria-label="Clone progress">
        <Icon name="kDown" />
        <LoadingBar
          label={taskText(`Cloning ${repoName(cloneTask.running.dest)}`, cloneTask.progress)}
          value={taskFraction(cloneTask.progress)}
        />
        <button class="bare link" onclick={() => onclone()}>Show</button>
        <button class="bare link" disabled={cancellingClone} onclick={cancelCloneRun}>{cancellingClone ? "Cancelling…" : "Cancel"}</button>
      </span>
      {#if fetchingMany}
        <span class="chip-busy">· Fetching {fetchingMany.done}/{fetchingMany.total}</span>
      {:else if libBusy}
        <span class="chip-busy">· {libBusy}</span>
      {/if}
    {:else if fetchingMany}
      <span class="task" aria-label="Fetch visible progress">
        <Icon name="kDown" />
        <LoadingBar
          label={fetchingMany.done >= fetchingMany.total
            ? "Refreshing visible statuses…"
            : `Fetching visible repositories… ${fetchingMany.done} of ${fetchingMany.total}`}
          value={fetchingMany.done >= fetchingMany.total ? null : fetchingMany.done / Math.max(1, fetchingMany.total)}
        />
        {#if oncancelfetchmany}
          <button class="bare link" disabled={cancellingMany} onclick={cancelFetchVisibleRun}>{cancellingMany ? "Cancelling…" : "Cancel"}</button>
        {/if}
      </span>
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
  <ContextMenu x={menu.x} y={menu.y} items={menu.items} onclose={() => (menu = null)} />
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
    --fold: 0.26s cubic-bezier(0.2, 0.7, 0.2, 1);
    /* Every level keeps nine tracks, so the columns ease between them (R15). Widths include each
       cell's 8 px padding. */
    --lib-cols: 20px minmax(188px, 0fr) minmax(148px, 1.2fr) 158px 93px 104px 68px 88px 46px;
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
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
    display: flex;
    align-items: center;
    gap: 6px;
    height: 26px;
    padding: 0 8px;
    border: 1px solid var(--line);
    border-radius: 5px;
    background: var(--bg);
  }
  .search input {
    flex: 1;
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
  .link {
    color: var(--l0);
  }
  .link:hover {
    text-decoration: underline;
  }
  .start {
    flex: 1;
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
  }
  .task {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
    color: var(--fg);
  }
  .chip-busy {
    color: var(--muted);
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .link:disabled {
    opacity: 0.6;
  }
  .link {
    all: unset;
    color: var(--l0);
    cursor: default;
  }
  .link:hover {
    text-decoration: underline;
  }
  .sp {
    flex: 1;
  }
  .bad {
    color: var(--bad-ink);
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
  .main.cols1 {
    --lib-cols: 20px minmax(0px, 1fr) minmax(0px, 0fr) 158px 93px 104px 68px 88px 46px;
  }
  .main.cols2 {
    --lib-cols: 20px minmax(0px, 1fr) minmax(0px, 0fr) 138px 93px 104px 0px 0px 0px;
  }
  .main.cols3 {
    --lib-cols: 20px minmax(0px, 1fr) minmax(0px, 0fr) 0px 78px 88px 0px 0px 0px;
  }
  .main:not(.cols0) :global(:is(.hd, .lr) > :nth-child(3)),
  .main:is(.cols2, .cols3) :global(:is(.hd, .lr) > :nth-child(n + 7)),
  .main.cols3 :global(:is(.hd, .lr) > :nth-child(4)) {
    opacity: 0;
  }
  @media (prefers-reduced-motion: reduce) {
    .main {
      --fold: 0s;
    }
  }
  .sidebtn.on {
    background: var(--sel);
  }
  .scrim {
    position: absolute;
    inset: 0;
    z-index: 19;
    background: color-mix(in srgb, #000 30%, transparent);
  }
  /* R14: a narrow window opens folders and filters as a drawer over the list; R15 glides between the two. */
  .body.narrow {
    grid-template-columns: minmax(0, 1fr);
  }
  .body.narrow > :global(.side-split) {
    display: none;
  }
  .body.narrow > :global(.side) {
    position: absolute;
    top: 0;
    bottom: 0;
    left: 0;
    z-index: 20;
    width: min(280px, calc(100% - 48px));
    box-shadow: 0 10px 40px color-mix(in srgb, #000 28%, transparent);
    transform: translateX(-105%);
    visibility: hidden;
    transition:
      transform 0.26s cubic-bezier(0.2, 0.7, 0.2, 1),
      visibility 0s 0.26s;
  }
  .body.narrow.side-open > :global(.side) {
    transform: none;
    visibility: visible;
    transition: transform 0.26s cubic-bezier(0.2, 0.7, 0.2, 1);
  }
  .strip {
    overflow: hidden;
    interpolate-size: allow-keywords;
  }
  .strip > :global(.stats) {
    width: auto;
    overflow: hidden;
    transition:
      width 0.26s cubic-bezier(0.2, 0.7, 0.2, 1),
      opacity 0.26s;
  }
  .strip.narrow > :global(.stats) {
    width: 0;
    opacity: 0;
  }
  @media (prefers-reduced-motion: reduce) {
    .body > :global(.side),
    .strip > :global(.stats) {
      transition: none !important;
    }
  }
</style>
