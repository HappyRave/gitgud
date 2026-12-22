<script lang="ts">
  import { openExternalUrl } from "$lib/api";
  import { prefs } from "$lib/prefs.svelte";
  import { APP_VERSION, BUILD_CHANNEL } from "$lib/updates/version";
  import { allNotes, devSinceRelease, type Note, releaseNotes, whatsNew } from "$lib/updates/whatsNew.svelte";

  const DEV_VIEW = "dev";
  const SITE = "https://happyrave.github.io/gitgud/changelog";

  let { notes = allNotes }: { notes?: readonly Note[] } = $props();

  const releases = $derived(releaseNotes(notes));
  /** Dev builds are listed on a dev build or with Dev chosen. */
  const devs = $derived(BUILD_CHANNEL === "dev" || prefs.updateChannel === "dev" ? devSinceRelease(notes) : []);
  const sinceRelease = $derived(releases[0]?.version ?? null);
  const showingDev = $derived(whatsNew.version === DEV_VIEW || (whatsNew.version !== null && devs.some((d) => d.version === whatsNew.version)));
  const current = $derived(showingDev ? null : (notes.find((n) => n.version === whatsNew.version) ?? releases[0] ?? null));

  const day = (date: string | null, long = false) =>
    date
      ? new Date(`${date}T12:00:00Z`).toLocaleDateString("en-GB", long ? { day: "numeric", month: "long", year: "numeric" } : { day: "numeric", month: "short" })
      : "";

  function pick(version: string) {
    whatsNew.version = version;
  }

  let linkError = $state<string | null>(null);

  /** Links in the notes open in the browser, never inside the app. */
  function follow(event: MouseEvent) {
    const a = (event.target as HTMLElement).closest("a");
    if (a?.href) {
      event.preventDefault();
      linkError = null;
      openExternalUrl(a.href).catch((err) => (linkError = String(err)));
    }
  }
</script>

<div class="page">
  <nav class="vers" aria-label="Versions">
    <p class="g">Release</p>
    {#each releases as r (r.version)}
      <button type="button" class="bare it" class:on={current?.version === r.version} onclick={() => pick(r.version)}>
        <i></i><span class="v">{r.version}</span><span class="d">{day(r.date)}</span>
      </button>
    {:else}
      <p class="none">No release notes yet.</p>
    {/each}
    {#if devs.length}
      <p class="g"><span class="badge dev">dev</span> {sinceRelease ? `since ${sinceRelease}` : "builds"}</p>
      {#each devs as d (d.version)}
        <button type="button" class="bare it" class:on={showingDev} class:you={d.version === APP_VERSION} onclick={() => pick(DEV_VIEW)}>
          <i class="dv"></i><span class="v">{d.version}</span><span class="d">{day(d.date)}</span>
        </button>
      {/each}
    {/if}
  </nav>

  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
  <article class="art" onclick={follow}>
    {#if linkError}<p class="state err" role="alert">{linkError}</p>{/if}
    {#if showingDev}
      <h1 class="small">Dev builds{sinceRelease ? ` since ${sinceRelease}` : ""}</h1>
      <p class="meta"><span class="badge dev">dev</span>You're on {APP_VERSION}</p>
      {#each devs as d (d.version)}
        <div class="devrow">
          <div class="lane"><i></i></div>
          <div class="c">
            <p class="h">
              {d.version}
              {#if d.version === APP_VERSION}<span class="badge">you</span>{/if}
              <span class="d">{day(d.date)}{d.built ? ` · built ${d.built === "actions" ? "by GitHub Actions" : "locally"}` : ""}</span>
            </p>
            <div class="md">{@html d.html}</div>
          </div>
        </div>
      {/each}
      {#if releases[0]}
        <div class="devrow rel">
          <div class="lane"><i></i></div>
          <div class="c">
            <p class="h">{releases[0].version} <span class="badge rel">release</span><span class="d">{day(releases[0].date)}</span></p>
            <p class="sum">{releases[0].summary} <button type="button" class="link" onclick={() => pick(releases[0].version)}>Read</button></p>
          </div>
        </div>
      {/if}
    {:else if current}
      <h1>gitgud {current.version}</h1>
      <p class="meta">
        <span class="badge rel">release</span>{day(current.date, true)}
        · <a href="{SITE}/#{`v${current.version}`.replace(/[^\w-]/g, '-')}">on the website</a>
      </p>
      <div class="md">{@html current.html}</div>
    {:else}
      <p class="none">Nothing to show yet.</p>
    {/if}
  </article>
</div>

<style>
  .page {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: 236px 1fr;
    background: var(--panel);
  }
  .vers {
    overflow: auto;
    padding: 12px 8px;
    border-right: 1px solid var(--line);
    background: var(--bg);
  }
  .g {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 10px 8px 4px;
    font: 600 10.5px var(--body);
    letter-spacing: 0.4px;
    text-transform: uppercase;
    color: var(--muted);
  }
  .g:first-child {
    margin-top: 0;
  }
  .it {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    padding: 4px 8px;
    border-radius: 5px;
    font: 12px var(--mono);
    color: var(--fg);
    white-space: nowrap;
    text-align: left;
  }
  .it:hover {
    background: var(--hover);
  }
  .it.on {
    background: var(--sel);
  }
  .it i {
    flex: none;
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--l0);
  }
  .it i.dv {
    background: var(--l4);
  }
  .it.you .v {
    font-weight: 600;
  }
  .it .d {
    margin-left: auto;
    color: var(--muted);
    font: 11px var(--body);
  }
  .none {
    margin: 4px 8px;
    color: var(--muted);
    font-size: 12px;
  }
  .art {
    overflow: auto;
    padding: 24px 32px 40px;
    max-width: 760px;
  }
  h1 {
    margin: 0 0 4px;
    font: 600 24px var(--body);
  }
  h1.small {
    font-size: 20px;
  }
  .meta {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 0 0 18px;
    color: var(--muted);
    font-size: 12px;
  }
  .meta a,
  .md :global(a) {
    color: var(--l0);
  }
  .md {
    font-size: 13.5px;
    line-height: 1.55;
  }
  .md :global(p:first-child) {
    font-size: 14.5px;
  }
  .md :global(h2) {
    margin: 22px 0 6px;
    font: 600 15px var(--body);
  }
  .md :global(h3) {
    margin: 16px 0 4px;
    font: 600 13.5px var(--body);
  }
  .md :global(img) {
    display: block;
    max-width: 100%;
    margin: 10px 0;
    border: 1px solid var(--line);
    border-radius: 8px;
  }
  .md :global(code) {
    font-family: var(--mono);
    font-size: 12px;
  }
  .md :global(ul) {
    padding-left: 20px;
  }
  .devrow {
    display: grid;
    grid-template-columns: 18px 1fr;
    gap: 8px;
  }
  .lane {
    position: relative;
    display: flex;
    justify-content: center;
  }
  .lane::before {
    content: "";
    position: absolute;
    top: 0;
    bottom: 0;
    width: 2px;
    background: color-mix(in srgb, var(--l4) 45%, transparent);
  }
  .lane i {
    position: relative;
    margin-top: 5px;
    width: 9px;
    height: 9px;
    border-radius: 50%;
    background: var(--l4);
  }
  .devrow.rel .lane::before {
    bottom: auto;
    height: 6px;
  }
  .devrow.rel .lane i {
    background: var(--l0);
  }
  .c {
    padding-bottom: 14px;
  }
  .h {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 0 0 2px;
    font: 600 12.5px var(--mono);
  }
  .h .d {
    color: var(--muted);
    font: 11.5px var(--body);
  }
  .c .md {
    font-size: 12.5px;
  }
  .c .md :global(p:first-child) {
    font-size: 12.5px;
  }
  .c .md :global(ul) {
    margin: 2px 0;
  }
  .sum {
    margin: 0;
    color: var(--muted);
    font-size: 12.5px;
  }
</style>
