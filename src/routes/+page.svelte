<script lang="ts">
  import { onDestroy, onMount, untrack } from "svelte";
  import { gitInfo, libraryReveal, setGraphOrder, setWindowTitle } from "$lib/api";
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
  import { folderChoices, pathKey } from "$lib/library/filter";
  import { Library } from "$lib/library/library.svelte";
  import { applyDensity, applyTheme, prefs } from "$lib/prefs.svelte";

  /** The git every command runs; Settings › Git replaces it. */
  let git = $state(gitInfo());

  const library = new Library(() => closePanel("quickSwitch"));
  const tabs = library.tabs;
  const libShown = $derived(tabs.activePath === null && !whatsNew.shown);
  $effect(() => {
    if (!whatsNew.shown && tabs.activePath !== null) {
      const k = pathKey(tabs.activePath);
      untrack(() => tabs.mounted.add(k));
    }
  });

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
  let repoViews = $state<Record<string, ReturnType<typeof RepoView> | undefined>>({});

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

  function selectTab(path: string | null) {
    whatsNew.shown = false;
    tabs.select(path);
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
    if ((tabs.activePath === null || whatsNew.shown) && library.ready) {
      setWindowTitle(whatsNew.shown ? "gitgud · What's new" : "gitgud · Library").catch((err) =>
        console.error("window title:", err),
      );
    }
  });

  listenWhileMounted(jobCenter.follow());
  listenWhileMounted(followRepoChanges());
  listenWhileMounted(followRepoNews());
  listenWhileMounted(library.follow());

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
    await library.load();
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
    onadd={() => library.add()}
    libraryMenu={() => [
      { label: "Add a repository…", run: () => library.add() },
      { label: "Clone…", run: () => library.openClone() },
      { label: "Scan a folder…", why: library.scanning ? "a scan is running" : null, run: () => library.scan() },
    ]}
    onquickswitch={() => (panel = "quickSwitch")}
    onpalette={() => (panel = "palette")}
    onshortcuts={() => (panel = "shortcuts")}
    onsettings={() => (panel = "settings")}
    onerror={library.report}
    whatsNew={whatsNewTab()}
    onwhatsnew={showWhatsNew}
    onclosewhatsnew={closeWhatsNew}
  />

  {#if library.error}
    <ErrorBanner
      error={library.error}
      fixes={["settings"]}
      onfix={() => (panel = "settings")}
      ondismiss={() => (library.error = null)}
    />
  {/if}

  {#if library.unreadable && libShown}
    <ErrorBanner
      error={library.unreadable}
      fixes={["libraryFolder"]}
      onfix={() => libraryReveal().catch(library.report)}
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
        <LibraryView active={libShown} suspended={appModalOpen} {library} {git} />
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
              onopenother={() => library.add()}
              onstatuschange={(dirty) => tabs.setDirty(tab.path, dirty)}
              onopenfail={(error) => library.openFailed(tab.path, error)}
              onsettled={() => tabs.settled(tab.path)}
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
    repos={library.snapshot.repos}
    folders={library.snapshot.folders}
    openPaths={tabs.keys}
    onopen={library.open}
    onaddrepo={() => {
      closePanel("quickSwitch");
      library.add();
    }}
    onscanfolder={() => library.scan()}
    onclone={() => {
      closePanel("quickSwitch");
      library.openClone();
    }}
    onclose={() => closePanel("quickSwitch")}
  />
{/if}

{#if library.scanned}
  <ScanFolderDialog
    scan={library.scanned.found}
    rescanOf={library.scanned.rescanOf}
    onadd={(entries, removeIds) => library.applyScan(entries, removeIds)}
    oncancel={() => (library.scanned = null)}
  />
{/if}

{#if library.cloning}
  <CloneDialog
    folders={folderChoices(library.snapshot.folders)}
    error={library.cloning.error}
    onstart={(request) => library.clone(request)}
    oncancel={() => library.closeClone()}
  />
{/if}

{#if panel === "palette"}
  <CommandPalette
    repo={activeCtx?.actions ?? null}
    onopenrepo={() => library.add()}
    onscanfolder={() => library.scan()}
    onclone={() => library.openClone()}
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
    items={[{ label: "Copy", hint: "Ctrl+C", run: () => navigator.clipboard.writeText(text).catch(library.report) }]}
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
{:else if settingsRepo && panel === "settings" && settingsModal.error}
  <p class="err" role="alert">Couldn't open Settings: {settingsModal.error}</p>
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
