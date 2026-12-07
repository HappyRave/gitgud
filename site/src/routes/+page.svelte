<script lang="ts">
  import { FAST, HOME_ROWS, HOOD, INTUITIVE, SIMPLE, SUB, UNITY } from "$lib/content";
  import { REPO_URL, formatDate } from "$lib/release";
  import Files from "$lib/components/Files.svelte";
  import Hero from "$lib/components/Hero.svelte";
  import Shell from "$lib/components/Shell.svelte";
  import Shot from "$lib/components/Shot.svelte";

  let { data } = $props();
  const latest = $derived(data.latest);

  let rowEls = $state<HTMLElement[]>([]);
  let nowDot = $state<HTMLElement>();
  let track = $state<HTMLElement>();
  let title = $state<HTMLElement>();

  const row = (id: string) => HOME_ROWS.find((r) => r.id === id)!;
</script>

<svelte:head>
  <title>gitgud · Git, at a glance</title>
  <meta name="description" content={SUB} />
  <meta property="og:title" content="gitgud · Git, at a glance" />
  <meta property="og:description" content={SUB} />
  <style>
    :root {
      --p: 0;
    }
  </style>
  <noscript>
    <style>
      :root {
        --p: 1 !important;
      }
      .hero-wrap {
        display: none;
      }
    </style>
  </noscript>
</svelte:head>

{#snippet meta(id: string, extra = "")}
  {@const r = row(id)}
  <div class="meta">
    {#if r.hash}<span>{r.hash}</span>{/if}
    {#each r.refs ?? [] as [name, lane] (name)}<span class="chip" style:color={lane === 1 ? "var(--l1)" : "var(--l0)"}>{name}</span>{/each}
    {#if extra}<span>{extra}</span>{/if}
  </div>
{/snippet}

{#snippet download()}
  <div class="dl">
    <a class="btn pri" href={latest.installer ?? latest.url}>Download for Windows</a>
    {#if latest.portable}<a class="btn" href={latest.portable}>Portable zip</a>{/if}
  </div>
  <div class="dlmeta">{latest.tag} · Windows 10 / 11 · x64 · installer or portable</div>
{/snippet}

<Shell active="home" {latest} rows={HOME_ROWS} bind:rowEls bind:nowDot>
  <div class="track" bind:this={track}></div>

  <section class="commit intro" id="intro" data-section="intro">
    {@render meta("intro", `released ${formatDate(latest.date)}`)}
    <h2 bind:this={title}>Git, at a glance.</h2>
    <p class="lead">{SUB}</p>
    {@render download()}
    <div class="shot"><Shot name="overview" alt="gitgud: the commit graph, branches and the working copy with a diff" /></div>
  </section>

  <section class="commit" id="simple" data-section="simple">
    {@render meta("simple")}
    <h2>Everything you do every day</h2>
    <p class="lead">The three things you do all day, each one obvious.</p>
    <div class="three">
      {#each SIMPLE as s (s.title)}
        <div><Shot name={s.shot} alt={s.title} /><h3>{s.title}</h3><p>{s.text}</p></div>
      {/each}
    </div>
  </section>

  <section class="commit" id="fast" data-section="fast">
    {@render meta("fast")}
    <h2>Fast, and we measured it</h2>
    <p class="lead">Measured on real repos, not promised.</p>
    <div class="stat">
      {#each FAST as [big, small] (small)}<div><b>{big}</b><span>{small}</span></div>{/each}
    </div>
    <Shot name="big-repo" alt="A big repository's history in gitgud" />
  </section>

  <section class="commit" id="intuitive" data-section="intuitive">
    {@render meta("intuitive")}
    <h2>Knows what you mean</h2>
    <p class="lead">It speaks git, and it speaks it plainly.</p>
    <Files items={INTUITIVE} />
    <Shot name="palette" alt="The command palette, with the git command behind each action" />
  </section>

  <section class="commit" id="hood" data-section="hood">
    {@render meta("hood")}
    <h2>And a lot under the hood</h2>
    <p class="lead">When you need more, it's there.</p>
    <Files items={HOOD} />
  </section>

  <section class="commit unity" id="unity" data-section="unity">
    {@render meta("unity")}
    <h2>Making games in Unity?</h2>
    <p class="lead">If your repo is a Unity project, gitgud knows. No server, no new VCS.</p>
    <Files items={UNITY} side />
    <Shot name="unity" alt="A Unity prefab merged property by property" />
  </section>

  <section class="commit" id="download" data-section="download">
    <div class="meta"><span>{latest.tag}</span></div>
    <h2>Get gitgud</h2>
    <p class="lead">Installer or portable zip. Uses your git 2.45+ or its own bundled one, and updates itself.</p>
    {@render download()}
  </section>

  <section class="commit" id="initial" data-section="initial">
    {@render meta("initial")}
    <h2>Initial commit</h2>
    <p class="lead">gitgud is open source under the MIT license. Made with Rust, Tauri and Svelte.</p>
    <div class="links muted"><a href={REPO_URL}>GitHub</a><a href="{REPO_URL}/releases">Releases</a><a href="{REPO_URL}/issues">Issues</a></div>
  </section>
</Shell>

<div class="hero-wrap">
  <Hero rows={HOME_ROWS} {rowEls} {nowDot} {track} {title} {latest} />
</div>

<style>
  .track {
    height: 75vh;
  }

  .commit {
    padding: 30px 40px 36px;
    border-bottom: 1px solid var(--line);
    scroll-margin-top: var(--bar-h);
    opacity: clamp(0, calc(var(--p) * 3 - 2), 1);
  }

  .intro {
    opacity: 1;
  }

  .intro > :not(h2) {
    opacity: clamp(0, calc(var(--p) * 6 - 5), 1);
  }

  .intro h2 {
    opacity: clamp(0, calc((var(--p) - 0.995) * 1000), 1);
    font-size: 52px;
    letter-spacing: -0.025em;
  }

  .meta {
    display: flex;
    gap: 10px;
    align-items: center;
    flex-wrap: wrap;
    font: 12px var(--mono);
    color: var(--muted);
    margin-bottom: 8px;
  }

  h2 {
    font-size: 30px;
    letter-spacing: -0.015em;
    line-height: 1;
    padding: 0.05em 0;
    margin-bottom: 10px;
  }

  .lead {
    color: var(--muted);
    font-size: 15.5px;
    max-width: 62ch;
    margin-bottom: 18px;
  }

  .dl {
    display: flex;
    gap: 10px;
    flex-wrap: wrap;
  }

  .dlmeta {
    font: 12.5px var(--mono);
    color: var(--muted);
    margin: 10px 0 0;
  }

  .shot {
    margin-top: 26px;
  }

  .three {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 16px;
  }

  .three h3 {
    font-size: 15.5px;
    margin: 10px 0 2px;
  }

  .three p {
    font-size: 13.5px;
    color: var(--muted);
  }

  .stat {
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    border: 1px solid var(--line);
    border-radius: 8px;
    overflow: hidden;
    margin-bottom: 18px;
  }

  .stat > div {
    padding: 14px 16px;
    border-left: 1px solid var(--line);
  }

  .stat > div:first-child {
    border-left: 0;
  }

  .stat b {
    display: block;
    font: 700 25px var(--display);
    letter-spacing: -0.02em;
    color: var(--l2);
  }

  .stat span {
    font-size: 13px;
    color: var(--muted);
  }

  .unity {
    background: linear-gradient(90deg, color-mix(in srgb, var(--l1) 9%, var(--bg)), var(--bg) 75%);
  }

  .links {
    display: flex;
    gap: 18px;
    font-size: 14px;
  }

  .links a:hover {
    color: var(--fg);
  }

  @media (max-width: 759px) {
    .commit {
      padding: 24px 18px 28px;
      scroll-margin-top: calc(var(--bar-h) + 40px);
    }

    .intro h2 {
      font-size: 40px;
    }

    .three,
    .stat {
      grid-template-columns: minmax(0, 1fr);
    }

    .stat > div {
      border-left: 0;
      border-top: 1px solid var(--line);
    }

    .stat > div:first-child {
      border-top: 0;
    }
  }
</style>
