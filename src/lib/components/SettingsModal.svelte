<script lang="ts">
  import { tick, untrack } from "svelte";
  import { toolDiagnostics, unityRepoSetupStatus, type ToolDiagnostics, type UnityRepoSetupStatus } from "$lib/api";
  import { registerModal, useFocusTrap } from "$lib/modal.svelte";
  import GitSettings from "./GitSettings.svelte";
  import AgentsSection from "./settings/AgentsSection.svelte";
  import AppearanceSection from "./settings/AppearanceSection.svelte";
  import CachesSection from "./settings/CachesSection.svelte";
  import CommitSection from "./settings/CommitSection.svelte";
  import FetchSection from "./settings/FetchSection.svelte";
  import IdentitySection from "./settings/IdentitySection.svelte";
  import LaunchSection from "./settings/LaunchSection.svelte";
  import PreviewsSection from "./settings/PreviewsSection.svelte";
  import RadarSection from "./settings/RadarSection.svelte";
  import RemotesSection from "./settings/RemotesSection.svelte";
  import SshSection from "./settings/SshSection.svelte";
  import ToolsSection from "./settings/ToolsSection.svelte";
  import UnitySetupSection from "./settings/UnitySetupSection.svelte";
  import Icon from "./Icon.svelte";

  let {
    open = true,
    activeRepoId = null,
    activeRepoName = null,
    onclose,
  }: {
    open?: boolean;
    activeRepoId?: number | null;
    activeRepoName?: string | null;
    onclose: () => void;
  } = $props();

  let modalEl = $state<HTMLDivElement>();
  const modal = registerModal(() => open);
  useFocusTrap(
    () => modalEl ?? null,
    () => open && modal.isTop,
  );
  let refreshNonce = $state(0);
  let prevOpen = untrack(() => open);
  let diagLoaded = false;
  let loadSeq = 0;

  let activeSection = $state("sec-identity");
  let error = $state<string | null>(null);
  let diag = $state<ToolDiagnostics | null>(null);
  // undefined while the check runs, null when it failed.
  let unitySetup = $state<UnityRepoSetupStatus | null | undefined>(undefined);
  const unityShown = $derived(unitySetup === undefined || unitySetup?.isUnity);

  const report = (message: string | null) => (error = message);

  const appSections = [
    { id: "sec-identity", label: "Git Identity" },
    { id: "sec-git", label: "Git" },
    { id: "sec-ssh", label: "SSH" },
    { id: "sec-appearance", label: "Appearance & Diff" },
    { id: "sec-commit", label: "Commit messages" },
    { id: "sec-previews", label: "Previews" },
    { id: "sec-fetch", label: "Background fetch" },
    { id: "sec-radar", label: "Overlap radar" },
    { id: "sec-launch", label: "Terminal & editor" },
    { id: "sec-tools", label: "Tools & Diagnostics" },
  ];
  const repoSections = $derived(
    activeRepoId == null
      ? []
      : [
          { id: "sec-remotes", label: "Remotes" },
          { id: "sec-caches", label: "Caches" },
          ...(unityShown ? [{ id: "sec-unity", label: "Unity Setup" }] : []),
          { id: "sec-agents", label: "Coding Agents" },
        ],
  );

  function jumpTo(id: string) {
    activeSection = id;
    document.getElementById(id)?.scrollIntoView?.({ behavior: "smooth", block: "start" });
  }

  function loadSettings(repoId: number | null) {
    const seq = ++loadSeq;
    if (!diagLoaded) {
      diagLoaded = true;
      toolDiagnostics().then(
        (d) => {
          if (seq === loadSeq) {
            diag = d;
          }
        },
        (err) => {
          diagLoaded = false;
          if (seq === loadSeq) {
            error = String(err);
          }
        },
      );
    }
    if (repoId != null) {
      unitySetup = undefined;
      unityRepoSetupStatus(repoId).then(
        (s) => {
          if (seq === loadSeq) {
            unitySetup = s;
          }
        },
        (err) => {
          console.error("unity setup:", err);
          if (seq === loadSeq) {
            unitySetup = null;
          }
        },
      );
    } else {
      unitySetup = null;
    }
  }

  $effect(() => {
    const isOpen = open;
    const repoId = activeRepoId;
    if (!isOpen) {
      prevOpen = false;
      return;
    }
    const reopened = !prevOpen;
    prevOpen = true;
    if (reopened) {
      untrack(() => {
        refreshNonce += 1;
      });
      error = null;
    }
    tick().then(() => {
      if (open && modalEl && !modalEl.contains(document.activeElement)) {
        modalEl.focus();
      }
    });
    loadSettings(repoId);
  });
</script>

{#snippet railButton(s: { id: string; label: string })}
  <button type="button" class="bare rail-btn" class:on={activeSection === s.id} onclick={() => jumpTo(s.id)}>{s.label}</button>
{/snippet}

<div class="overlay" class:shut={!open} role="presentation" onclick={(e) => e.target === e.currentTarget && onclose()}>
  <div
    bind:this={modalEl}
    class="modal"
    role="dialog"
    aria-modal="true"
    aria-label="Settings"
    tabindex="-1"
    onkeydown={(e) => {
      if (e.key === "Escape" && modal.isTop) {
        e.preventDefault();
        e.stopPropagation();
        onclose();
      }
    }}
  >
    <div class="hdr">
      <h2>Settings</h2>
      <button type="button" class="bare x" aria-label="Close" onclick={onclose}><Icon name="close" /></button>
    </div>

    {#if error}
      <p class="err" role="alert">{error}</p>
    {/if}

    <div class="layout">
      <nav class="rail" aria-label="Settings sections">
        <p class="rail-h">App</p>
        {#each appSections as s (s.id)}{@render railButton(s)}{/each}
        {#if repoSections.length}
          <p class="rail-h" title={activeRepoName ?? undefined}>
            Repository{#if activeRepoName}&nbsp;· <span class="rail-repo">{activeRepoName}</span>{/if}
          </p>
          {#each repoSections as s (s.id)}{@render railButton(s)}{/each}
        {/if}
      </nav>

      {#key refreshNonce}
        <div class="content">
        <p class="group-h">App</p>
        <section id="sec-identity" class="sec kit">
          <IdentitySection {activeRepoId} {activeRepoName} onerror={report} />
        </section>
        <section id="sec-git" class="sec" aria-label="Git">
          <GitSettings {activeRepoId} />
        </section>
        <section id="sec-ssh" class="sec kit" aria-label="SSH">
          <SshSection {activeRepoId} onerror={report} />
        </section>
        <section id="sec-appearance" class="sec kit">
          <AppearanceSection />
        </section>
        <section id="sec-commit" class="sec kit">
          <CommitSection />
        </section>
        <section id="sec-previews" class="sec kit">
          <PreviewsSection />
        </section>
        <section id="sec-fetch" class="sec kit">
          <FetchSection />
        </section>
        <section id="sec-radar" class="sec kit">
          <RadarSection {activeRepoId} {activeRepoName} onerror={report} />
        </section>
        <section id="sec-launch" class="sec kit">
          <LaunchSection />
        </section>
        <section id="sec-tools" class="sec kit">
          <ToolsSection {activeRepoId} onerror={report} />
        </section>

        {#if activeRepoId != null}
          <p class="group-h">
            Repository{#if activeRepoName}&nbsp;· <span class="rail-repo">{activeRepoName}</span>{/if}
          </p>
          <section id="sec-remotes" class="sec kit" aria-label="Remotes">
            <RemotesSection repoId={activeRepoId} onerror={report} />
          </section>
          <section id="sec-caches" class="sec kit" aria-label="Caches">
            <CachesSection repoId={activeRepoId} lfsInstalled={!!diag?.lfsVersion} onerror={report} />
          </section>
          {#if unitySetup?.isUnity}
            <section id="sec-unity" class="sec kit" aria-label="Unity Project Setup">
              <UnitySetupSection repoId={activeRepoId} bind:setup={unitySetup} onerror={report} />
            </section>
          {:else if unitySetup === undefined}
            <section id="sec-unity" class="sec kit" aria-label="Unity Project Setup" aria-busy="true">
              <h3>Unity Project Setup</h3>
              <dl class="diag">
                {#each ["Serialization", ".gitignore", ".gitattributes"] as name (name)}
                  <dt>{name}</dt>
                  <dd><span class="skel" style:width="220px"></span></dd>
                {/each}
              </dl>
            </section>
          {/if}
          <section id="sec-agents" class="sec kit" aria-label="Coding Agents">
            <AgentsSection repoId={activeRepoId} onerror={report} />
          </section>
        {/if}
        </div>
      {/key}
    </div>
  </div>
</div>

<style>
  .overlay {
    position: fixed;
    inset: 0;
    background: rgba(15, 20, 28, 0.42);
    display: flex;
    justify-content: center;
    align-items: center;
    z-index: 40;
  }
  .overlay.shut {
    display: none;
  }
  .modal {
    width: min(740px, 94vw);
    height: 86vh;
    display: flex;
    flex-direction: column;
    overflow: hidden;
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 10px;
    box-shadow: 0 18px 46px rgba(0, 0, 0, 0.28);
  }
  .hdr {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 12px 16px;
    border-bottom: 1px solid var(--line);
    flex: none;
  }
  h2 {
    margin: 0;
    font: 600 15px var(--display);
  }
  .layout {
    display: grid;
    grid-template-columns: 168px minmax(0, 1fr);
    min-height: 0;
    flex: 1;
  }
  .rail {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 10px 8px;
    background: var(--bg);
    border-right: 1px solid var(--line);
  }
  .rail-h {
    margin: 10px 10px 4px;
    font: 600 10px var(--mono);
    letter-spacing: 0.06em;
    text-transform: uppercase;
    color: var(--muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .rail-h:first-child {
    margin-top: 0;
  }
  .rail-repo {
    color: var(--l0);
    text-transform: none;
    letter-spacing: 0;
  }
  .rail-btn {
    width: 100%;
    text-align: left;
    padding: 6px 10px;
    border-radius: 5px;
    font: 500 12px var(--body);
    color: var(--muted);
  }
  .rail-btn:hover {
    background: var(--hover);
    color: var(--fg);
  }
  .rail-btn.on {
    background: var(--sel);
    color: var(--fg);
    font-weight: 600;
  }
  .content {
    overflow-y: auto;
    padding: 14px 18px;
    min-width: 0;
  }
  .sec {
    padding-top: 14px;
    margin-top: 14px;
    border-top: 1px solid var(--line);
  }
  .sec:first-of-type,
  .group-h + .sec {
    border-top: 0;
    padding-top: 0;
    margin-top: 0;
  }
  /* Sticks while scrolling, so it's always clear whether a section is app-wide or this repo's. */
  .group-h {
    position: sticky;
    top: -14px;
    z-index: 1;
    margin: 24px -18px 14px;
    padding: 7px 18px;
    background: var(--bg);
    border-top: 1px solid var(--line);
    border-bottom: 1px solid var(--line);
    font: 600 10.5px var(--mono);
    letter-spacing: 0.06em;
    text-transform: uppercase;
    color: var(--muted);
  }
  .group-h:first-child {
    margin-top: -14px;
    border-top: 0;
  }
  .err {
    margin: 10px 16px 0;
    padding: 6px 8px;
    border-radius: 5px;
    background: var(--bad);
    color: var(--bad-ink);
    font-size: 12px;
  }
  .x {
    padding: 2px 6px;
    border-radius: 4px;
    color: var(--muted);
  }
  .x:hover {
    background: var(--hover);
    color: var(--fg);
  }

  /* What every section shares. */
  .kit :global(h3) {
    margin: 0 0 8px;
    font: 600 11px var(--mono);
    color: var(--muted);
    text-transform: uppercase;
    letter-spacing: 0.05em;
  }
  .kit :global(.prefs) {
    display: grid;
    gap: 8px;
  }
  .kit :global(.prefs .hint) {
    margin: 0;
    font-size: 11px;
    color: var(--muted);
  }
  .kit :global(.prefs label:not(.chk)) {
    display: grid;
    grid-template-columns: 96px 1fr;
    gap: 8px;
    align-items: center;
    font-size: 12px;
  }
  .kit :global(.chk) {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 12px;
    padding-top: 2px;
  }
  .kit :global(input[type="text"]),
  .kit :global(input[type="email"]),
  .kit :global(select) {
    height: 26px;
    padding: 0 8px;
    border: 1px solid var(--line);
    border-radius: 5px;
    background: var(--bg);
    color: var(--fg);
    font: inherit;
  }
  .kit :global(.ok) {
    color: var(--add-ink);
    font-size: 11.5px;
  }
  .kit :global(.diag) {
    display: grid;
    grid-template-columns: 96px 1fr;
    gap: 6px 10px;
    margin: 0;
    font-size: 12px;
    align-items: baseline;
  }
  .kit :global(.diag dt) {
    color: var(--muted);
  }
  .kit :global(.diag dd) {
    margin: 0;
    overflow-wrap: anywhere;
  }
  .kit :global(.mono) {
    font-family: var(--mono);
    font-size: 11px;
  }
  .kit :global(.gcache) {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px 8px;
  }
  @media (max-width: 560px) {
    .layout {
      grid-template-columns: 1fr;
    }
    .rail {
      flex-direction: row;
      overflow-x: auto;
      border-right: 0;
      border-bottom: 1px solid var(--line);
    }
    .rail-btn {
      width: auto;
      white-space: nowrap;
    }
    .rail-h {
      display: none;
    }
  }
</style>
