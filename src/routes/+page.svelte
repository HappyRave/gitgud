<script lang="ts">
  import { onDestroy, onMount, untrack } from "svelte";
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
  import { followRepoChanges, followRepoNews } from "$lib/repo/events";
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
  import TabBar from "$lib/components/chrome/TabBar.svelte";
  import UpdateDialog from "$lib/components/dialogs/UpdateDialog.svelte";
  import WhatsNewView from "$lib/components/chrome/WhatsNewView.svelte";
  import { closeWhatsNew, onLaunch, showWhatsNew, whatsNew, whatsNewTab } from "$lib/updates/whatsNew.svelte";
  import { blockBrowserMenu } from "$lib/browserMenu";
  import { installPress } from "$lib/press";
  import { installRadioKeys } from "$lib/radioKeys";
  import { anyModalOpen } from "$lib/modal.svelte";
  import { jobCenter } from "$lib/jobs/center.svelte";
  import { cloneTask, type CloneRequest } from "$lib/library/clone.svelte";
  import { repoName } from "$lib/text";
  import { checkForUpdates, dismissOffer, scheduleUpdateChecks, skipOffer, updates } from "$lib/updates/updates.svelte";
  import { checkLatestGit } from "$lib/updates/gitLatest.svelte";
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
  import { OpenTabs } from "$lib/library/openTabs.svelte";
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
  const tabs = new OpenTabs(() => library.repos, persistTabs);
  const libShown = $derived(tabs.activePath === null && !whatsNew.shown);
  $effect(() => {
    if (!whatsNew.shown && tabs.activePath !== null) {
      const k = pathKey(tabs.activePath);
      untrack(() => tabs.mounted.add(k));
    }
  });
  let booted = $state(false);
  let globalError = $state.raw<Failure | null>(null);
  /** Why the Library couldn't be read; its file stays as it is until the app restarts. */
  let libraryError = $state.raw<Failure | null>(null);

  type Panel = "quickSwitch" | "palette" | "shortcuts" | "settings";
  /** The app's own panel over the tabs, one at a time. */
  let panel = $state<Panel | null>(null);
  /** Closes `which`, and leaves any other panel open. */
  const closePanel = (which: Panel) => {
    if (panel === which) {
      panel = null;
    }
  };
  /** The section Settings opens at, when something asked for one. */
  let settingsSection = $state<string | null>(null);
  $effect(() => {
    if (panel !== "settings") {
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

  const appModalOpen = $derived(anyModalOpen());
  const activeCtx = $derived(
    tabs.activePath !== null ? (repoViews[pathKey(tabs.activePath)]?.getPaletteContext() ?? null) : null,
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
    if (panel !== "settings") {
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
    tabs.applySummaries(byKey);
  }

  function persistTabs() {
    if (!booted || libraryError) {
      return;
    }
    librarySaveTabs({
      openPaths: tabs.list.map((t) => t.path),
      activePath: tabs.activePath,
    }).catch((err) => console.error("save tabs:", err));
  }

  function openRepoTab(path: string) {
    closePanel("quickSwitch");
    globalError = null;
    whatsNew.shown = false;
    tabs.open(path);
  }

  function selectTab(path: string | null) {
    whatsNew.shown = false;
    tabs.select(path);
  }

  const showError = (err: unknown) => {
    globalError = failure(err);
  };

  function onTabOpenFailed(path: string, error: Failure) {
    globalError = error;
    tabs.drop(path);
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
    closePanel("quickSwitch");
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

  const PANEL_KEYS: [Panel, (event: KeyboardEvent) => boolean][] = [
    ["palette", isCommandPaletteKey],
    ["settings", isSettingsKey],
    ["quickSwitch", isQuickSwitchKey],
  ];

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
    const toggled = PANEL_KEYS.find(([, pressed]) => pressed(event))?.[0];
    if (toggled) {
      // These keys swap the app's own panels; any other dialog keeps them.
      if (!appModalOpen || panel !== null) {
        event.preventDefault();
        panel = panel === toggled ? null : toggled;
      }
      return;
    }
    if (isShortcutSheetKey(event) && !appModalOpen) {
      event.preventDefault();
      panel = "shortcuts";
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
    if (isCloseTabKey(event) && tabs.activePath !== null) {
      event.preventDefault();
      tabs.close(tabs.activePath);
      return;
    }
    const dir = tabCycleKey(event);
    if (dir !== null && tabs.list.length > 0) {
      event.preventDefault();
      whatsNew.shown = false;
      tabs.cycle(dir);
    }
  }

  $effect(() => {
    if ((tabs.activePath === null || whatsNew.shown) && booted) {
      setWindowTitle(whatsNew.shown ? "gitgud · What's new" : "gitgud · Library").catch((err) =>
        console.error("window title:", err),
      );
    }
  });

  listenWhileMounted(jobCenter.follow());
  listenWhileMounted(followRepoChanges());
  listenWhileMounted(followRepoNews());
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
      tabs.restore(library.tabs);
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
    tabs={tabs.list}
    activePath={tabs.activePath}
    onselect={selectTab}
    onclose={(path) => tabs.close(path)}
    onadd={() => chooseAndOpenRepo()}
    libraryMenu={() => [
      { label: "Add a repository…", run: () => void chooseAndOpenRepo() },
      { label: "Clone…", run: () => (cloneOpen = true) },
      { label: "Scan a folder…", why: scanning ? "a scan is running" : null, run: () => void runScanFolder() },
    ]}
    onquickswitch={() => (panel = "quickSwitch")}
    onpalette={() => (panel = "palette")}
    onshortcuts={() => (panel = "shortcuts")}
    onsettings={() => (panel = "settings")}
    onerror={showError}
    whatsNew={whatsNewTab()}
    onwhatsnew={showWhatsNew}
    onclosewhatsnew={closeWhatsNew}
  />

  {#if globalError}
    <ErrorBanner
      error={globalError}
      fixes={["settings"]}
      onfix={() => (panel = "settings")}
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
          openPaths={tabs.keys}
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

    {#each tabs.list as tab (pathKey(tab.path))}
      {@const tabKey = pathKey(tab.path)}
      {@const isTabActive = !whatsNew.shown && tabs.isActive(tab.path)}
      {#if isTabActive || tabs.mounted.has(tabKey)}
        <div class="view" class:off={!isTabActive} hidden={!isTabActive}>
          <PaneGuard what="This repository" text="Something in its tab broke. Nothing in the repository changed, and your other tabs still work.">
            <RepoView
              bind:this={repoViews[tabKey]}
              path={tab.path}
              active={isTabActive}
              suspended={appModalOpen}
              {git}
              onopenother={() => chooseAndOpenRepo()}
              onstatuschange={(dirty) => tabs.setDirty(tab.path, dirty)}
              onopenfail={(error) => onTabOpenFailed(tab.path, error)}
              onopensettings={(section) => {
                settingsSection = section ?? null;
                panel = "settings";
              }}
            />
          </PaneGuard>
        </div>
      {/if}
    {/each}
  </div>
</div>

{#if panel === "quickSwitch"}
  <QuickSwitch
    repos={library.repos}
    folders={library.folders}
    openPaths={tabs.keys}
    onopen={openRepoTab}
    onaddrepo={() => {
      closePanel("quickSwitch");
      chooseAndOpenRepo();
    }}
    onscanfolder={runScanFolder}
    onclone={() => {
      closePanel("quickSwitch");
      cloneOpen = true;
    }}
    onclose={() => closePanel("quickSwitch")}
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

{#if panel === "palette"}
  <CommandPalette
    repo={activeCtx?.actions ?? null}
    onopenrepo={() => chooseAndOpenRepo()}
    onscanfolder={runScanFolder}
    onclone={() => {
      cloneOpen = true;
    }}
    onquickswitch={() => (panel = "quickSwitch")}
    onshortcuts={() => (panel = "shortcuts")}
    onsettings={() => (panel = "settings")}
    onclose={() => closePanel("palette")}
  />
{/if}

{#if panel === "shortcuts"}
  <ShortcutSheet onclose={() => closePanel("shortcuts")} />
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
    <PaneGuard what="This settings page" onclose={() => closePanel("settings")}>
      <Settings
        open={panel === "settings"}
        activeRepoId={settingsRepo.id}
        activeRepoName={settingsRepo.name}
        section={settingsSection}
        onclose={() => closePanel("settings")}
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
