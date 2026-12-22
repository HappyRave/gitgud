<script lang="ts">
  import { onDestroy, onMount, untrack } from "svelte";
  import { SvelteSet } from "svelte/reactivity";
  import {
    gitInfo,
    launchPath,
    libraryAddRepos,
    libraryApplyScan,
    libraryLoad,
    libraryRescanFolder,
    libraryReveal,
    libraryLocateRepo,
    librarySaveTabs,
    librarySummaries,
    fetchMany,
    onFetchManyProgress,
    pickFolder,
    scanFolder,
    setGraphOrder,
    setWindowTitle,
    type AddRepoEntry,
    type FetchManyProgress,
    type LibrarySnapshot,
    type ScanResult,
  } from "$lib/api";
  import { type Failure, failure } from "$lib/failure";
  import { LazyComponent } from "$lib/lazy.svelte";
  import { listenWhileMounted } from "$lib/listen";
  import CloneDialog from "$lib/components/dialogs/CloneDialog.svelte";
  import CommandPalette from "$lib/components/chrome/CommandPalette.svelte";
  import ContextMenu from "$lib/components/chrome/ContextMenu.svelte";
  import ErrorBanner from "$lib/components/chrome/ErrorBanner.svelte";
  import LibraryView from "$lib/components/library/LibraryView.svelte";
  import PaneGuard from "$lib/components/chrome/PaneGuard.svelte";
  import QuickSwitch from "$lib/components/chrome/QuickSwitch.svelte";
  import RepoView from "$lib/components/repo/RepoView.svelte";
  import ScanFolderDialog from "$lib/components/dialogs/ScanFolderDialog.svelte";
  import ShortcutSheet from "$lib/components/chrome/ShortcutSheet.svelte";
  import TabBar, { type RepoTabInfo } from "$lib/components/chrome/TabBar.svelte";
  import UpdateDialog from "$lib/components/dialogs/UpdateDialog.svelte";
  import WhatsNewView from "$lib/components/chrome/WhatsNewView.svelte";
  import { closeWhatsNew, onLaunch, showWhatsNew, whatsNew, whatsNewTab } from "$lib/whatsNew.svelte";
  import { blockBrowserMenu } from "$lib/browserMenu";
  import { installPress } from "$lib/press";
  import { installRadioKeys } from "$lib/radioKeys";
  import { anyModalOpen } from "$lib/modal.svelte";
  import { jobCenter } from "$lib/jobs/center.svelte";
  import { cloneTask, type CloneRequest } from "$lib/clone.svelte";
  import { repoName } from "$lib/text";
  import { checkForUpdates, dismissOffer, scheduleUpdateChecks, skipOffer, updates } from "$lib/updates.svelte";
  import { checkLatestGit } from "$lib/gitLatest.svelte";
  import {
    isCloseTabKey,
    isCommandPaletteKey,
    isQuickSwitchKey,
    isJobsKey,
    isSettingsKey,
    isShortcutSheetKey,
    tabCycleKey,
    textSizeKey,
  } from "$lib/keys";
  import { stepTextSize } from "$lib/textSize";
  import { folderChoices, folderPathLabel, pathKey } from "$lib/library/filter";
  import { applyDensity, applyTheme, prefs } from "$lib/prefs.svelte";

  /** The git every command runs; Settings › Git replaces it. */
  let git = $state(gitInfo());

  const EMPTY_LIBRARY: LibrarySnapshot = {
    version: 1,
    folders: [],
    repos: [],
    tabs: { openPaths: [], activePath: null },
    undoAction: null,
    redoAction: null,
  };

  let library = $state<LibrarySnapshot>(EMPTY_LIBRARY);
  let openTabs = $state<RepoTabInfo[]>([]);
  let activePath = $state<string | null>(null);
  const mountedTabs = new SvelteSet<string>();
  const libShown = $derived(activePath === null && !whatsNew.shown);
  let prevTabOnOpen = $state<string | null>(null);
  $effect(() => {
    if (!whatsNew.shown && activePath !== null) {
      const k = pathKey(activePath);
      untrack(() => mountedTabs.add(k));
    }
  });
  let booted = $state(false);
  let globalError = $state.raw<Failure | null>(null);
  /** Why the Library couldn't be read; its file stays as it is until the app restarts. */
  let libraryError = $state.raw<Failure | null>(null);

  let quickSwitchOpen = $state(false);
  let paletteOpen = $state(false);
  let shortcutsOpen = $state(false);
  let settingsOpen = $state(false);
  /** The section Settings opens at, when something asked for one. */
  let settingsSection = $state<string | null>(null);
  $effect(() => {
    if (!settingsOpen) {
      settingsSection = null;
    }
  });
  let copyMenu = $state<{ x: number; y: number; text: string } | null>(null);
  let scanResult = $state<ScanResult | null>(null);
  /** The Library folder the open scan dialog rescans, if it is a rescan. */
  let rescanOf = $state<string | null>(null);
  let cloneOpen = $state(false);
  let cloneError = $state<string | null>(null);
  let fetchingMany = $state<FetchManyProgress | null>(null);
  let libActivities: { id: number; label: string }[] = [];
  let libActSeq = 0;
  let scanning = $state(false);
  let fetchManyErrors: string[] = [];
  let libBusy = $state<string | null>(null);
  let repoViews = $state<Record<string, ReturnType<typeof RepoView> | undefined>>({});

  async function runLibActivity<T>(label: string, run: () => Promise<T>): Promise<T> {
    const id = ++libActSeq;
    libActivities.push({ id, label });
    libBusy = label;
    try {
      return await run();
    } finally {
      libActivities = libActivities.filter((a) => a.id !== id);
      libBusy = libActivities.at(-1)?.label ?? null;
    }
  }

  const openPathSet = $derived(new Set(openTabs.map((t) => pathKey(t.path))));
  const appModalOpen = $derived(anyModalOpen());
  const activeCtx = $derived(
    activePath !== null ? (repoViews[pathKey(activePath)]?.getPaletteContext() ?? null) : null,
  );

  // Settings stays mounted once opened, so reopening reruns none of its reads; opened on another repo, it remounts.
  let settingsRepo = $state<{ id: number | null; name: string | null } | null>(null);
  const settingsModal = new LazyComponent("SettingsModal", () => import("$lib/components/settings/SettingsModal.svelte"));
  $effect(() => {
    if (settingsRepo) {
      settingsModal.load();
    }
  });
  $effect(() => {
    if (!settingsOpen) {
      return;
    }
    const id = activeCtx?.repoId ?? null;
    const name = activeCtx?.repoName ?? null;
    untrack(() => {
      if (settingsRepo?.id !== id || settingsRepo.name !== name) {
        settingsRepo = { id, name };
      }
    });
  });

  $effect(() => {
    applyTheme(prefs.theme);
    applyDensity(prefs.density);
  });

  function applySummaries(summaries: LibrarySnapshot["repos"][number]["cached"][]) {
    const byKey = new Map(summaries.filter((s): s is NonNullable<typeof s> => !!s).map((s) => [pathKey(s.path), s]));
    if (byKey.size === 0) {
      return;
    }
    library = {
      ...library,
      repos: library.repos.map((r) => {
        const s = byKey.get(pathKey(r.path));
        return s ? { ...r, cached: s } : r;
      }),
    };
    openTabs = openTabs.map((t) => {
      const s = byKey.get(pathKey(t.path));
      return s ? { ...t, dirtyCount: s.dirtyCount, locksHeld: s.locksHeld } : t;
    });
  }

  function makeTabInfo(path: string): RepoTabInfo {
    const k = pathKey(path);
    const libRepo = library.repos.find((r) => pathKey(r.path) === k);
    return {
      path,
      name: libRepo?.name ?? repoName(path),
      dirtyCount: libRepo?.cached?.dirtyCount ?? 0,
      locksHeld: libRepo?.cached?.locksHeld ?? 0,
    };
  }

  function persistTabs() {
    if (!booted || libraryError) {
      return;
    }
    librarySaveTabs({
      openPaths: openTabs.map((t) => t.path),
      activePath,
    }).catch((err) => console.error("save tabs:", err));
  }

  function openRepoTab(path: string) {
    quickSwitchOpen = false;
    globalError = null;
    whatsNew.shown = false;
    const k = pathKey(path);
    const existing = openTabs.find((t) => pathKey(t.path) === k);
    if (existing) {
      activePath = existing.path;
      persistTabs();
      return;
    }
    prevTabOnOpen = activePath;
    openTabs = [...openTabs, makeTabInfo(path)];
    activePath = path;
    persistTabs();
  }

  function selectTab(path: string | null) {
    whatsNew.shown = false;
    if (path !== null) {
      prevTabOnOpen = activePath;
    }
    activePath = path;
    persistTabs();
  }

  function closeTab(path: string) {
    const k = pathKey(path);
    const idx = openTabs.findIndex((t) => pathKey(t.path) === k);
    if (idx < 0) {
      return;
    }
    mountedTabs.delete(k);
    const next = openTabs.filter((_, i) => i !== idx);
    openTabs = next;
    if (activePath !== null && pathKey(activePath) === k) {
      const fallback = next[Math.min(idx, next.length - 1)]?.path ?? null;
      activePath = fallback;
    }
    persistTabs();
  }

  const showError = (err: unknown) => {
    globalError = failure(err);
  };

  function onTabOpenFailed(path: string, error: Failure) {
    const k = pathKey(path);
    mountedTabs.delete(k);
    openTabs = openTabs.filter((t) => pathKey(t.path) !== k);
    if (activePath !== null && pathKey(activePath) === k) {
      activePath =
        prevTabOnOpen && openTabs.some((t) => pathKey(t.path) === pathKey(prevTabOnOpen!)) ? prevTabOnOpen : null;
    }
    globalError = error;
    persistTabs();
  }

  function updateTabDirty(path: string, dirtyCount: number) {
    const k = pathKey(path);
    // A new array makes the title bar measure its tabs again.
    if (!openTabs.some((t) => pathKey(t.path) === k && t.dirtyCount !== dirtyCount)) {
      return;
    }
    openTabs = openTabs.map((t) => (pathKey(t.path) === k ? { ...t, dirtyCount } : t));
  }

  async function chooseAndOpenRepo(folderId?: string | null) {
    const picked = await pickFolder();
    if (!picked) {
      return;
    }
    openRepoTab(picked);
    if (!libraryError && !library.repos.some((r) => pathKey(r.path) === pathKey(picked))) {
      const folderPath = folderId ? folderPathLabel(library.folders, folderId) : null;
      libraryAddRepos([{ path: picked, folderPath }])
        .then((snap) => (library = snap))
        .catch(showError);
    }
  }

  async function runScanFolder() {
    if (scanning) {
      return;
    }
    quickSwitchOpen = false;
    const root = await pickFolder("Scan folder for Git repositories");
    if (!root) {
      return;
    }
    scanning = true;
    try {
      scanResult = await runLibActivity("Scanning folder…", () => scanFolder(root));
    } catch (err) {
      showError(err);
    } finally {
      scanning = false;
    }
  }

  async function rescanFolder(folderId: string) {
    if (scanning) {
      return;
    }
    scanning = true;
    try {
      scanResult = await runLibActivity("Rescanning folder…", () => libraryRescanFolder(folderId));
      rescanOf = folderPathLabel(library.folders, folderId);
    } catch (err) {
      showError(err);
    } finally {
      scanning = false;
    }
  }

  async function addScannedRepos(entries: AddRepoEntry[], removeIds: string[]) {
    scanResult = null;
    rescanOf = null;
    try {
      library = await runLibActivity("Updating library…", () =>
        removeIds.length > 0 ? libraryApplyScan(entries, removeIds) : libraryAddRepos(entries),
      );
    } catch (err) {
      showError(err);
    }
  }

  async function locateMissingRepo(id: string) {
    const picked = await pickFolder("Locate moved repository");
    if (!picked) {
      return;
    }
    try {
      library = await runLibActivity("Locating repository…", () => libraryLocateRepo(id, picked));
    } catch (err) {
      showError(err);
    }
  }

  async function refreshSummaries(paths: string[]): Promise<boolean> {
    if (paths.length === 0) {
      return true;
    }
    try {
      applySummaries(await runLibActivity("Refreshing visible statuses…", () => librarySummaries(paths)));
      return true;
    } catch (err) {
      showError(err);
      return false;
    }
  }

  async function runFetchVisible(paths: string[]) {
    if (paths.length === 0 || fetchingMany) {
      return;
    }
    globalError = null;
    fetchManyErrors = [];
    fetchingMany = { done: 0, total: paths.length, path: "", error: null };
    try {
      const summaries = await fetchMany(paths);
      fetchingMany = { done: paths.length, total: paths.length, path: "", error: null };
      applySummaries(summaries);
    } catch (err) {
      const error = failure(err);
      if (error.kind !== "cancelled") {
        globalError = error;
      }
    } finally {
      fetchingMany = null;
      if (fetchManyErrors.length > 0 && !globalError) {
        const extra = fetchManyErrors.length > 3 ? ` (+${fetchManyErrors.length - 3} more)` : "";
        showError(`Fetch failed for ${fetchManyErrors.slice(0, 3).join("; ")}${extra}`);
      }
    }
  }

  async function startClone(request: CloneRequest) {
    cloneError = null;
    try {
      const cloned = await cloneTask.run(request);
      if (cloned === null) {
        return;
      }
      cloneOpen = false;
      // The clone is done and opens either way; a Library that can't be read again is told.
      library = await libraryLoad().catch((err) => {
        showError(err);
        return library;
      });
      openRepoTab(cloned);
    } catch (err) {
      if (cloneOpen) {
        cloneError = String(err);
      } else {
        showError(err);
      }
    }
  }

  function onGlobalKeydown(event: KeyboardEvent) {
    if (event.key === "F5" || event.key === "F7") {
      event.preventDefault();
      return;
    }
    const size = textSizeKey(event);
    if (size !== null) {
      event.preventDefault();
      void stepTextSize(size);
      return;
    }
    // These keys swap the app's own panels; any other dialog keeps them.
    const blockingDialog = appModalOpen && !(quickSwitchOpen || paletteOpen || shortcutsOpen || settingsOpen);
    if (isCommandPaletteKey(event)) {
      if (blockingDialog) {
        return;
      }
      event.preventDefault();
      quickSwitchOpen = false;
      shortcutsOpen = false;
      settingsOpen = false;
      paletteOpen = !paletteOpen;
      return;
    }
    if (isSettingsKey(event)) {
      if (blockingDialog) {
        return;
      }
      event.preventDefault();
      quickSwitchOpen = false;
      paletteOpen = false;
      shortcutsOpen = false;
      settingsOpen = !settingsOpen;
      return;
    }
    if (isQuickSwitchKey(event)) {
      if (blockingDialog) {
        return;
      }
      event.preventDefault();
      paletteOpen = false;
      shortcutsOpen = false;
      settingsOpen = false;
      quickSwitchOpen = !quickSwitchOpen;
      return;
    }
    if (isShortcutSheetKey(event) && !appModalOpen) {
      event.preventDefault();
      shortcutsOpen = true;
      return;
    }
    if (appModalOpen) {
      return;
    }
    if (isJobsKey(event)) {
      event.preventDefault();
      jobCenter.toggle();
      return;
    }
    if (isCloseTabKey(event) && whatsNew.shown) {
      event.preventDefault();
      closeWhatsNew();
      return;
    }
    if (isCloseTabKey(event) && activePath !== null) {
      event.preventDefault();
      closeTab(activePath);
      return;
    }
    const dir = tabCycleKey(event);
    if (dir !== null && openTabs.length > 0) {
      event.preventDefault();
      const order: (string | null)[] = [null, ...openTabs.map((t) => t.path)];
      const curIdx = activePath === null ? 0 : order.findIndex((p) => p !== null && pathKey(p) === pathKey(activePath!));
      const nextIdx = (Math.max(0, curIdx) + dir + order.length) % order.length;
      selectTab(order[nextIdx]);
    }
  }

  $effect(() => {
    if ((activePath === null || whatsNew.shown) && booted) {
      setWindowTitle(whatsNew.shown ? "gitgud · What's new" : "gitgud · Library").catch((err) =>
        console.error("window title:", err),
      );
    }
  });

  listenWhileMounted(jobCenter.follow());
  listenWhileMounted(
    onFetchManyProgress((p) => {
      if (!fetchingMany) {
        return;
      }
      fetchingMany = p;
      if (p.error) {
        fetchManyErrors.push(`${repoName(p.path)}: ${p.error}`);
      }
    }),
  );

  // Git for Windows' version check waits until the window and the first repo have shown.
  const GIT_CHECK_DELAY_MS = 3000;
  let gitCheckTimer: ReturnType<typeof setTimeout> | undefined;

  onMount(async () => {
    onLaunch();
    if (prefs.updateEvery !== "never") {
      void checkForUpdates(false);
    }
    // The backend starts in date order; tell it before any tab opens.
    if (prefs.graphOrder !== "date") {
      await setGraphOrder(prefs.graphOrder).catch((e) => console.error("gitgud: cannot set graph order", e));
    }
    const [launchRes, libRes] = await Promise.allSettled([launchPath(), libraryLoad()]);
    if (libRes.status === "fulfilled") {
      library = libRes.value;
    } else {
      libraryError = failure(libRes.reason);
    }
    booted = true;
    const launch = launchRes.status === "fulfilled" ? launchRes.value : null;
    if (launch) {
      openRepoTab(launch);
    } else if (library.tabs.openPaths.length > 0) {
      openTabs = library.tabs.openPaths.map(makeTabInfo);
      const savedActive = library.tabs.activePath;
      activePath =
        savedActive && openTabs.some((t) => pathKey(t.path) === pathKey(savedActive)) ? savedActive : openTabs[0].path;
    }
    gitCheckTimer = setTimeout(() => void checkLatestGit(false), GIT_CHECK_DELAY_MS);
  });

  $effect(() => scheduleUpdateChecks(prefs.updateEvery));
  onMount(() => installPress(document));
  onMount(() => installRadioKeys(document));

  onDestroy(() => {
    clearTimeout(gitCheckTimer);
  });
</script>

<svelte:window
  onkeydown={onGlobalKeydown}
  oncontextmenu={(e) => {
    const text = blockBrowserMenu(e);
    copyMenu = text ? { x: e.clientX, y: e.clientY, text } : null;
  }}
/>

<div class="shell">
  <TabBar
    tabs={openTabs}
    {activePath}
    onselect={selectTab}
    onclose={closeTab}
    onadd={() => chooseAndOpenRepo()}
    libraryMenu={() => [
      { label: "Add a repository…", run: () => void chooseAndOpenRepo() },
      { label: "Clone…", run: () => (cloneOpen = true) },
      { label: "Scan a folder…", why: scanning ? "a scan is running" : null, run: () => void runScanFolder() },
    ]}
    onquickswitch={() => (quickSwitchOpen = true)}
    onpalette={() => (paletteOpen = true)}
    onshortcuts={() => (shortcutsOpen = true)}
    onsettings={() => (settingsOpen = true)}
    onerror={showError}
    whatsNew={whatsNewTab()}
    onwhatsnew={showWhatsNew}
    onclosewhatsnew={closeWhatsNew}
  />

  {#if globalError}
    <ErrorBanner
      error={globalError}
      fixes={["settings"]}
      onfix={() => (settingsOpen = true)}
      ondismiss={() => (globalError = null)}
    />
  {/if}

  {#if libraryError && libShown}
    <ErrorBanner
      error={libraryError}
      fixes={["libraryFolder"]}
      onfix={() => libraryReveal().catch(showError)}
    />
  {/if}

  <div class="views">
    {#if whatsNew.open}
      <div class="view" class:off={!whatsNew.shown} hidden={!whatsNew.shown}>
        <WhatsNewView />
      </div>
    {/if}
    <div class="view" class:off={!libShown} hidden={!libShown}>
      <PaneGuard what="The Library" text="Something in it broke. Your open tabs still work.">
        <LibraryView
          active={libShown}
          suspended={appModalOpen}
          ready={booted}
          unreadable={libraryError !== null}
          {library}
          openPaths={openPathSet}
          {git}
          {fetchingMany}
          {libBusy}
          {scanning}
          onlibactivity={runLibActivity}
          onopen={openRepoTab}
          onadd={(folderId) => chooseAndOpenRepo(folderId)}
          onscan={runScanFolder}
          onrescan={rescanFolder}
          onclone={() => {
            cloneOpen = true;
          }}
          onlocate={locateMissingRepo}
          onfetchvisible={runFetchVisible}
          onlibrarychange={(snap) => (library = snap)}
          onrefreshsummaries={refreshSummaries}
          onerror={showError}
        />
      </PaneGuard>
    </div>

    {#each openTabs as tab (pathKey(tab.path))}
      {@const tabKey = pathKey(tab.path)}
      {@const isTabActive = !whatsNew.shown && activePath !== null && pathKey(activePath) === tabKey}
      {#if isTabActive || mountedTabs.has(tabKey)}
        <div class="view" class:off={!isTabActive} hidden={!isTabActive}>
          <PaneGuard what="This repository" text="Something in its tab broke. Nothing in the repository changed, and your other tabs still work.">
            <RepoView
              bind:this={repoViews[tabKey]}
              path={tab.path}
              active={isTabActive}
              suspended={appModalOpen}
              {git}
              onopenother={() => chooseAndOpenRepo()}
              onstatuschange={(dirty) => updateTabDirty(tab.path, dirty)}
              onopenfail={(error) => onTabOpenFailed(tab.path, error)}
              onopensettings={(section) => {
                settingsSection = section ?? null;
                settingsOpen = true;
              }}
            />
          </PaneGuard>
        </div>
      {/if}
    {/each}
  </div>
</div>

{#if quickSwitchOpen}
  <QuickSwitch
    repos={library.repos}
    folders={library.folders}
    openPaths={openPathSet}
    onopen={openRepoTab}
    onaddrepo={() => {
      quickSwitchOpen = false;
      chooseAndOpenRepo();
    }}
    onscanfolder={runScanFolder}
    onclone={() => {
      quickSwitchOpen = false;
      cloneOpen = true;
    }}
    onclose={() => (quickSwitchOpen = false)}
  />
{/if}

{#if scanResult}
  <ScanFolderDialog
    scan={scanResult}
    {rescanOf}
    onadd={addScannedRepos}
    oncancel={() => {
      scanResult = null;
      rescanOf = null;
    }}
  />
{/if}

{#if cloneOpen}
  <CloneDialog
    folders={folderChoices(library.folders)}
    error={cloneError}
    onstart={startClone}
    oncancel={() => {
      cloneOpen = false;
      cloneError = null;
    }}
  />
{/if}

{#if paletteOpen}
  <CommandPalette
    repo={activeCtx?.actions ?? null}
    onopenrepo={() => chooseAndOpenRepo()}
    onscanfolder={runScanFolder}
    onclone={() => {
      cloneOpen = true;
    }}
    onquickswitch={() => (quickSwitchOpen = true)}
    onshortcuts={() => (shortcutsOpen = true)}
    onsettings={() => (settingsOpen = true)}
    onclose={() => (paletteOpen = false)}
  />
{/if}

{#if shortcutsOpen}
  <ShortcutSheet onclose={() => (shortcutsOpen = false)} />
{/if}

{#if copyMenu}
  {@const text = copyMenu.text}
  <ContextMenu
    x={copyMenu.x}
    y={copyMenu.y}
    items={[{ label: "Copy", hint: "Ctrl+C", run: () => navigator.clipboard.writeText(text).catch(showError) }]}
    onclose={() => (copyMenu = null)}
  />
{/if}

{#if settingsRepo && settingsModal.current}
  {@const Settings = settingsModal.current}
  {#key settingsRepo.id}
    <PaneGuard what="This settings page" onclose={() => (settingsOpen = false)}>
      <Settings
        open={settingsOpen}
        activeRepoId={settingsRepo.id}
        activeRepoName={settingsRepo.name}
        section={settingsSection}
        onclose={() => (settingsOpen = false)}
        ongitchoice={() => (git = gitInfo())}
      />
    </PaneGuard>
  {/key}
{/if}

{#if updates.offer}
  <UpdateDialog offer={updates.offer} onskip={skipOffer} onlater={dismissOffer} />
{/if}

<style>
  .shell {
    height: 100vh;
    display: flex;
    flex-direction: column;
    background: var(--bg);
  }
  .views {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }
  .view {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }
  .view.off {
    display: none;
  }
</style>
