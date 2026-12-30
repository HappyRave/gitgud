<script lang="ts">
  import { tick, untrack } from "svelte";
  import { unityRepoSetupStatus, type GitInventory, type UnityRepoSetupStatus } from "$lib/api";
  import { isFindKey } from "$lib/keys";
  import { samePath } from "$lib/library/filter";
  import { markWords } from "$lib/markWords";
  import { reducedMotion } from "$lib/motion";
  import { prefs, setCommitHistory, setLfsPrefetch, type CommitHistory } from "$lib/prefs.svelte";
  import { whileFresh } from "$lib/whileFresh";
  import GitSettings from "./GitSettings.svelte";
  import ModalShell from "$lib/components/chrome/ModalShell.svelte";
  import AgentsSection from "./AgentsSection.svelte";
  import AppearanceSection from "./AppearanceSection.svelte";
  import CachesSection from "./CachesSection.svelte";
  import IdentitySection from "./IdentitySection.svelte";
  import LaunchSection from "./LaunchSection.svelte";
  import PreviewsSection from "./PreviewsSection.svelte";
  import RadarSection from "./RadarSection.svelte";
  import RemotesSection from "./RemotesSection.svelte";
  import SshSection from "./SshSection.svelte";
  import ToolsSection from "./ToolsSection.svelte";
  import UpdatesSection from "./UpdatesSection.svelte";
  import UnitySetupSection from "./UnitySetupSection.svelte";
  import Icon from "$lib/components/chrome/Icon.svelte";

  let {
    open = true,
    activeRepoId = null,
    activeRepoName = null,
    section = null,
    onclose,
    ongitchoice,
  }: {
    open?: boolean;
    activeRepoId?: number | null;
    activeRepoName?: string | null;
    /** The id of the section to open at. */
    section?: string | null;
    onclose: () => void;
    /** Another git was chosen: every later command runs it. */
    ongitchoice?: () => void;
  } = $props();

  let everOpened = $state(untrack(() => open));
  let prevOpen = untrack(() => open);
  let prevRepo = untrack(() => activeRepoId);
  /** Counts the openings and the repos shown: what reads its values on mount starts over with each. */
  let showing = $state(0);

  let activeSection = $state("sec-identity");
  let error = $state<string | null>(null);
  let gitInv = $state<GitInventory | null>(null);
  const activeGitInstall = $derived(
    gitInv?.active
      ? ([gitInv.system, gitInv.embedded, gitInv.custom].find((i) => i != null && samePath(i.path, gitInv!.active!.path)) ?? null)
      : null,
  );
  const lfsInstalled = $derived(!!activeGitInstall?.lfsVersion);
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
    { id: "sec-updates", label: "Updates" },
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

  let query = $state("");
  let field = $state<HTMLInputElement | null>(null);
  let content = $state<HTMLElement | null>(null);
  /** The sections holding every word typed; null with nothing typed. */
  let hits = $state.raw<Set<string> | null>(null);
  const out = (id: string) => !!hits && !hits.has(id);

  function search() {
    const words = query.toLowerCase().split(/\s+/).filter(Boolean);
    if (!words.length || !content) {
      hits = null;
      markWords([], []);
      return;
    }
    const found = [...content.querySelectorAll<HTMLElement>(".sec")].filter((s) => {
      const text = s.textContent?.toLowerCase() ?? "";
      return words.every((w) => text.includes(w));
    });
    hits = new Set(found.map((s) => s.id));
    markWords(found, words);
  }

  // Sections fill in as their reads come back: search again then.
  $effect(() => {
    const el = content;
    void query;
    untrack(search);
    if (!el || !query.trim()) {
      return;
    }
    const seen = new MutationObserver(search);
    seen.observe(el, { childList: true, characterData: true, subtree: true });
    return () => {
      seen.disconnect();
      markWords([], []);
    };
  });

  /** While a clicked section scrolls into view, the sections passing by don't take the rail. */
  let jumping = false;
  let jumpTimer: ReturnType<typeof setTimeout> | undefined;

  /** Ends the jump once nothing has scrolled for a moment, should `scrollend` never come. */
  function jumpOn() {
    clearTimeout(jumpTimer);
    jumpTimer = setTimeout(() => (jumping = false), reducedMotion() ? 50 : 600);
  }

  function followScroll() {
    if (jumping) {
      jumpOn();
      return;
    }
    if (!content) {
      return;
    }
    const shown = [...content.querySelectorAll<HTMLElement>(".sec:not([hidden])")];
    const top = content.getBoundingClientRect().top + 48;
    const atEnd = content.scrollTop > 0 && content.scrollTop + content.clientHeight >= content.scrollHeight - 2;
    const at = atEnd ? shown.at(-1) : (shown.findLast((s) => s.getBoundingClientRect().top <= top) ?? shown[0]);
    if (at) {
      activeSection = at.id;
    }
  }

  async function jumpTo(id: string) {
    if (out(id)) {
      query = "";
      hits = null;
      await tick();
    }
    activeSection = id;
    jumping = true;
    document.getElementById(id)?.scrollIntoView?.({ behavior: reducedMotion() ? "auto" : "smooth", block: "start" });
    jumpOn();
  }

  function onkeydown(event: KeyboardEvent) {
    if (isFindKey(event)) {
      event.preventDefault();
      field?.focus();
      field?.select();
    } else if (event.key === "Escape" && event.target === field && query) {
      event.preventDefault();
      event.stopPropagation();
      query = "";
    }
  }

  $effect(() => {
    const isOpen = open;
    const repoId = activeRepoId;
    if (!isOpen) {
      prevOpen = false;
      clearTimeout(jumpTimer);
      jumping = false;
      return;
    }
    const again = untrack(() => everOpened) && (!prevOpen || repoId !== prevRepo);
    everOpened = true;
    prevOpen = true;
    prevRepo = repoId;
    if (again) {
      error = null;
      query = "";
      untrack(() => (showing += 1));
    }
    tick().then(() => {
      if (open) {
        field?.focus();
        const at = untrack(() => section);
        if (at) {
          void jumpTo(at);
        }
      }
    });
    if (repoId === null) {
      unitySetup = null;
      return () => {
        clearTimeout(jumpTimer);
        jumping = false;
      };
    }
    unitySetup = undefined;
    const stop = whileFresh(
      unityRepoSetupStatus(repoId),
      (s) => (unitySetup = s),
      (err) => {
        console.error("unity setup:", err);
        unitySetup = null;
      },
    );
    return () => {
      stop();
      clearTimeout(jumpTimer);
      jumping = false;
    };
  });
</script>

{#snippet railButton(s: { id: string; label: string })}
  <button type="button" class="bare rail-btn" class:on={activeSection === s.id && !out(s.id)} class:out={out(s.id)} onclick={() => jumpTo(s.id)}>{s.label}</button>
{/snippet}

<ModalShell {open} label="Settings" overlayClass="center" cardClass="settings-modal" {onkeydown} {onclose}>
  <div class="hdr">
    <h2>Settings</h2>
    <button type="button" class="ghost icon sm" aria-label="Close" onclick={onclose}><Icon name="close" /></button>
  </div>

  {#if error}
    <p class="err" role="alert">{error}</p>
  {/if}

  {#if everOpened}
    <div class="layout">
      <nav class="rail" aria-label="Settings sections">
        <label class="find">
          <Icon name="search" />
          <input type="search" bind:this={field} bind:value={query} placeholder="Find a setting" aria-label="Find a setting" spellcheck="false" />
          {#if hits}<span class="n" aria-live="polite">{hits.size}</span>{/if}
        </label>
        <p class="rail-h">App</p>
        {#each appSections as s (s.id)}{@render railButton(s)}{/each}
        {#if repoSections.length}
          <p class="rail-h" title={activeRepoName ?? undefined}>
            Repository{#if activeRepoName}&nbsp;· <span class="rail-repo">{activeRepoName}</span>{/if}
          </p>
          {#each repoSections as s (s.id)}{@render railButton(s)}{/each}
        {/if}
      </nav>

      <div
        class="content"
        role="presentation"
        bind:this={content}
        onscroll={followScroll}
        onscrollend={() => (jumping = false)}
        onwheel={() => (jumping = false)}
        onpointerdown={() => (jumping = false)}
      >
        {#if hits?.size === 0}<p class="none">No setting mentions “{query.trim()}”.</p>{/if}
        <p class="group-h" hidden={appSections.every((s) => out(s.id))}>App</p>
        <section id="sec-identity" class="sec kit" hidden={out("sec-identity")}>
          {#key showing}<IdentitySection {activeRepoId} {activeRepoName} onerror={report} />{/key}
        </section>
        <section id="sec-git" class="sec kit" aria-label="Git" hidden={out("sec-git")}>
          <GitSettings {activeRepoId} initial={gitInv} oninventory={(inv) => (gitInv = inv)} onchoice={ongitchoice} />
        </section>
        <section id="sec-ssh" class="sec kit" aria-label="SSH" hidden={out("sec-ssh")}>
          {#key showing}<SshSection {activeRepoId} onerror={report} />{/key}
        </section>
        <section id="sec-appearance" class="sec kit" hidden={out("sec-appearance")}>
          <AppearanceSection />
        </section>
        <section id="sec-commit" class="sec kit" hidden={out("sec-commit")}>
          <h3>Commit messages</h3>
          <div class="prefs">
            <label>
              <span>Up / Down recall</span>
              <select value={prefs.commitHistory} onchange={(e) => setCommitHistory(e.currentTarget.value as CommitHistory)}>
                <option value="global">Messages sent in any repo</option>
                <option value="repo">Messages sent in this repo</option>
              </select>
            </label>
            <p class="hint">In the commit box, Up on the first line steps back through messages you committed in gitgud, Down steps forward to what you were typing.</p>
          </div>
        </section>
        <section id="sec-previews" class="sec kit" hidden={out("sec-previews")}>
          <PreviewsSection />
        </section>
        <section id="sec-fetch" class="sec kit" hidden={out("sec-fetch")}>
          <h3>Background fetch</h3>
          <div class="prefs">
            <label class="chk">
              <input type="checkbox" checked={prefs.lfsPrefetch} onchange={(e) => setLfsPrefetch(e.currentTarget.checked)} />
              <span>Also download the LFS files your branch's upstream brings, so pulling doesn't wait for them</span>
            </label>
            <p class="hint">Runs in the open tab every 2 minutes, after the fetch. A pull downloads whatever is still missing either way.</p>
          </div>
        </section>
        <section id="sec-radar" class="sec kit" hidden={out("sec-radar")}>
          {#key showing}<RadarSection {activeRepoId} {activeRepoName} onerror={report} />{/key}
        </section>
        <section id="sec-launch" class="sec kit" hidden={out("sec-launch")}>
          <LaunchSection />
        </section>
        <section id="sec-updates" class="sec kit" aria-label="Updates" hidden={out("sec-updates")}>
          <UpdatesSection {onclose} />
        </section>
        <section id="sec-tools" class="sec kit" hidden={out("sec-tools")}>
          {#key showing}<ToolsSection {activeRepoId} onerror={report} onupdates={() => jumpTo("sec-updates")} />{/key}
        </section>

        {#if activeRepoId != null}
          <p class="group-h" hidden={repoSections.every((s) => out(s.id))}>
            Repository{#if activeRepoName}&nbsp;· <span class="rail-repo">{activeRepoName}</span>{/if}
          </p>
          <section id="sec-remotes" class="sec kit" aria-label="Remotes" hidden={out("sec-remotes")}>
            {#key showing}<RemotesSection repoId={activeRepoId} onerror={report} />{/key}
          </section>
          <section id="sec-caches" class="sec kit" aria-label="Caches" hidden={out("sec-caches")}>
            {#key showing}<CachesSection repoId={activeRepoId} {lfsInstalled} onerror={report} />{/key}
          </section>
          {#if unitySetup?.isUnity}
            <section id="sec-unity" class="sec kit" aria-label="Unity Setup" hidden={out("sec-unity")}>
              <UnitySetupSection repoId={activeRepoId} bind:setup={unitySetup} onerror={report} />
            </section>
          {:else if unitySetup === undefined}
            <section id="sec-unity" class="sec kit" aria-label="Unity Setup" aria-busy="true" hidden={out("sec-unity")}>
              <h3>Unity Setup</h3>
              <dl class="diag">
                {#each ["Serialization", ".gitignore", ".gitattributes"] as name (name)}
                  <dt>{name}</dt>
                  <dd><span class="skel" style:width="220px"></span></dd>
                {/each}
              </dl>
            </section>
          {/if}
          <section id="sec-agents" class="sec kit" aria-label="Coding Agents" hidden={out("sec-agents")}>
            {#key showing}<AgentsSection repoId={activeRepoId} onerror={report} />{/key}
          </section>
        {/if}
      </div>
    </div>
  {/if}
</ModalShell>

<style>
  :global(.modal-card.settings-modal) {
    width: min(740px, 94vw);
    height: 86vh;
    display: flex;
    flex-direction: column;
    overflow: hidden;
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
    grid-template: minmax(0, 1fr) / 168px minmax(0, 1fr);
    min-height: 0;
    flex: 1;
  }
  .rail {
    display: flex;
    flex-direction: column;
    gap: 2px;
    overflow-y: auto;
    padding: 10px 8px;
    background: var(--bg);
    border-right: 1px solid var(--line);
  }
  .find {
    display: flex;
    align-items: center;
    gap: 6px;
    height: 26px;
    margin-bottom: 10px;
    padding: 0 8px;
    border: 1px solid var(--line);
    border-radius: 5px;
    background: var(--panel);
    color: var(--muted);
    flex: none;
  }
  .find:focus-within {
    border-color: var(--l0);
  }
  .find input {
    flex: 1;
    min-width: 0;
    height: 100%;
    padding: 0;
    border: 0;
    outline: none;
    background: transparent;
    font: 12px var(--body);
  }
  .find input::-webkit-search-cancel-button {
    display: none;
  }
  .find .n {
    font: 10.5px var(--mono);
  }
  .none {
    color: var(--muted);
  }
  .rail-h {
    flex: none;
    margin: 10px 10px 4px;
    font: 600 10px var(--mono);
    letter-spacing: 0.06em;
    text-transform: uppercase;
    color: var(--muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .find + .rail-h {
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
  .rail-btn.out {
    opacity: 0.45;
  }
  .content {
    overflow-y: auto;
    padding: 14px 18px;
    min-width: 0;
  }
  .sec {
    /* Clear of the sticky group header. */
    scroll-margin-top: 22px;
  }
  .sec:not([hidden]) ~ .sec {
    padding-top: 14px;
    margin-top: 14px;
    border-top: 1px solid var(--line);
  }
  /* The repository group's first section shown, right under its header. */
  .group-h ~ .group-h ~ .sec:not(.group-h ~ .group-h ~ .sec:not([hidden]) ~ .sec) {
    border-top: 0;
    padding-top: 0;
    margin-top: 0;
    scroll-margin-top: 41px;
  }
  /* Sticks while scrolling, so it's always clear whether a section is app-wide or this repo's. */
  .group-h {
    position: sticky;
    top: -14px;
    z-index: var(--z-sticky);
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
  .group-h:first-child,
  .group-h[hidden] ~ .group-h {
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

  /* What every section shares. */
  .kit :global {
    h3 {
      margin: 0 0 8px;
      font: 600 11px var(--mono);
      color: var(--muted);
      text-transform: uppercase;
      letter-spacing: 0.05em;
    }
    .sec-h {
      display: flex;
      align-items: center;
      justify-content: space-between;
      margin-bottom: 8px;
    }
    .sec-h h3 {
      margin: 0;
    }
    .running {
      display: flex;
      align-items: baseline;
      flex-wrap: wrap;
      gap: 6px;
      margin: 0 0 8px;
      font-size: 12px;
    }
    .cards {
      display: grid;
      grid-template-columns: repeat(auto-fit, minmax(220px, 1fr));
      gap: 8px;
    }
    .card-h {
      display: flex;
      align-items: center;
      gap: 6px;
    }
    .card-t {
      font: 600 12px var(--body);
      margin-right: auto;
    }
    p.err {
      margin: 0 0 8px;
      padding: 6px 8px;
      border-radius: 5px;
      background: var(--bad);
      color: var(--bad-ink);
      font-size: 12px;
    }
    .prefs {
      display: grid;
      gap: 8px;
    }
    .prefs .hint {
      margin: 0;
      font-size: 11px;
      color: var(--muted);
    }
    .prefs label:not(.chk) {
      display: grid;
      grid-template-columns: 184px minmax(0, 1fr);
      gap: 8px;
      align-items: center;
      font-size: 12px;
    }
    .chk {
      padding-top: 2px;
    }
    input[type="text"],
    input[type="email"],
    input[type="number"],
    select {
      height: 26px;
      padding: 0 8px;
    }
    .prefs select {
      justify-self: start;
      min-width: 180px;
      max-width: 100%;
    }
    input[type="number"] {
      width: 96px;
    }
    .ok {
      font-size: 11.5px;
    }
    .diag {
      display: grid;
      grid-template-columns: 96px minmax(0, 1fr);
      gap: 6px 10px;
      margin: 0;
      font-size: 12px;
      align-items: baseline;
    }
    .diag dt {
      color: var(--muted);
    }
    .diag dd {
      margin: 0;
      overflow-wrap: anywhere;
    }
    .mono {
      font-size: 11px;
    }
    .gcache {
      display: flex;
      align-items: center;
      flex-wrap: wrap;
      gap: 6px 8px;
    }
  }
  :global(.kit .card) {
    display: flex;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
    margin: 0;
    padding: 8px 10px;
    border: 1px solid var(--line);
    border-radius: 7px;
    background: var(--bg);
  }
  @media (max-width: 560px) {
    .layout {
      grid-template: auto minmax(0, 1fr) / minmax(0, 1fr);
    }
    .rail {
      flex-direction: row;
      overflow-x: auto;
      border-right: 0;
      border-bottom: 1px solid var(--line);
    }
    .find {
      width: 150px;
      margin: 0;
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
