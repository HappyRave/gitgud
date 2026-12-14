<script lang="ts">
  import type { Row } from "$lib/content";
  import { formatDate } from "$lib/release";
  import Shell from "$lib/components/Shell.svelte";

  let { data } = $props();

  let view = $state<"release" | "dev">("release");
  $effect(() => {
    if (location.hash.includes("-dev-")) {
      view = "dev";
    }
  });

  const anchor = (tag: string) => tag.replace(/[^\w-]/g, "-");
  const day = (date: string | null) => (date ? formatDate(`${date}T12:00:00Z`) : "");
  const rows = $derived(
    view === "release"
      ? data.releases.map((r, i): Row => ({ id: anchor(r.tag), title: r.summary || r.name, hash: r.tag, refs: i === 0 ? [["latest", 0]] : undefined }))
      : data.dev.map((d, i): Row => ({ id: anchor(`v${d.version}`), title: d.version, hash: day(d.date), lane: 1, refs: i === 0 ? [["dev", 1]] : undefined })),
  );
</script>

<svelte:head>
  <title>gitgud · Changelog</title>
  <meta name="description" content="What changed in each gitgud release." />
</svelte:head>

<Shell active="changelog" latest={data.latest} {rows} pane={view === "release" ? "Releases" : "Dev builds"}>
  <div class="switch">
    <div class="seg" role="group" aria-label="Channel">
      <button type="button" class:on={view === "release"} aria-pressed={view === "release"} onclick={() => (view = "release")}>Release</button>
      <button type="button" class:on={view === "dev"} aria-pressed={view === "dev"} onclick={() => (view = "dev")}>Dev</button>
    </div>
    <p>
      {view === "release"
        ? "What changed in each release."
        : "Test builds, newest first. Get them in gitgud: Settings › Updates › Dev. Going back to Release never loses work."}
    </p>
  </div>
  {#if view === "dev"}
    {#each data.dev as d, i (d.version)}
      <section class="commit" id={anchor(`v${d.version}`)} data-section={anchor(`v${d.version}`)}>
        <div class="meta">
          <span>v{d.version}</span>
          {#if i === 0}<span class="chip" style:color="var(--l4)">newest</span>{/if}
          <span>{day(d.date)}{d.built ? ` · built ${d.built === "actions" ? "by GitHub Actions" : "locally"}` : ""}</span>
        </div>
        <div class="notes">{@html d.html}</div>
        <div class="dl">
          {#if d.installer}<a class="btn sm" href={d.installer}>Installer</a>{/if}
          {#if d.url}<a class="btn sm" href={d.url}>On GitHub</a>{/if}
        </div>
      </section>
    {:else}
      <section class="commit"><p class="empty">No dev builds since the latest release.</p></section>
    {/each}
  {:else}
  {#each data.releases as r, i (r.tag)}
    <section class="commit" id={anchor(r.tag)} data-section={anchor(r.tag)}>
      <div class="meta">
        <span>{r.tag}</span>
        {#if i === 0}<span class="chip" style:color="var(--l0)">latest</span>{/if}
        <span>released {formatDate(r.date)}</span>
      </div>
      <h2>{r.name}</h2>
      <div class="notes">{@html r.html}</div>
      <div class="dl">
        {#if r.installer}<a class="btn {i === 0 ? 'pri' : ''} sm" href={r.installer}>Installer</a>{/if}
        {#if r.portable}<a class="btn sm" href={r.portable}>Portable zip</a>{/if}
        <a class="btn sm" href={r.url}>On GitHub</a>
      </div>
    </section>
  {/each}
  {/if}
</Shell>

<style>
  .switch {
    display: flex;
    align-items: center;
    gap: 14px;
    flex-wrap: wrap;
    padding: 20px 40px;
    border-bottom: 1px solid var(--line);
    color: var(--muted);
    font-size: 13.5px;
  }

  .seg {
    display: inline-flex;
    border: 1px solid var(--line);
    border-radius: 7px;
    overflow: hidden;
  }

  .seg button {
    padding: 4px 14px;
    border: 0;
    background: transparent;
    color: var(--muted);
    font: 600 13px var(--body);
    cursor: pointer;
  }

  .seg button.on {
    background: var(--panel);
    color: var(--fg);
  }

  .empty {
    color: var(--muted);
  }

  .notes :global(img) {
    max-width: 100%;
    border: 1px solid var(--line);
    border-radius: 8px;
  }

  .commit {
    padding: 30px 40px 34px;
    border-bottom: 1px solid var(--line);
    scroll-margin-top: var(--bar-h);
  }

  .meta {
    display: flex;
    gap: 10px;
    align-items: center;
    font: 12px var(--mono);
    color: var(--muted);
    margin-bottom: 8px;
  }

  h2 {
    font-size: 28px;
    letter-spacing: -0.015em;
    line-height: 1.15;
    margin-bottom: 14px;
  }

  .notes {
    max-width: 78ch;
    color: var(--muted);
    font-size: 14.5px;
  }

  .notes :global(p),
  .notes :global(ul),
  .notes :global(table) {
    margin: 0 0 12px;
  }

  .notes :global(ul) {
    padding-left: 20px;
    list-style: disc;
  }

  .notes :global(li) {
    margin: 3px 0;
  }

  .notes :global(h1),
  .notes :global(h2),
  .notes :global(h3) {
    font-size: 15px;
    color: var(--fg);
    margin: 18px 0 8px;
  }

  .notes :global(code) {
    font: 12.5px var(--mono);
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 4px;
    padding: 0 4px;
  }

  .notes :global(a) {
    color: var(--l0);
  }

  .notes :global(table) {
    border-collapse: collapse;
    font-size: 12.5px;
    display: block;
    overflow-x: auto;
  }

  .notes :global(td),
  .notes :global(th) {
    border: 1px solid var(--line);
    padding: 4px 8px;
    text-align: left;
  }

  .dl {
    display: flex;
    gap: 8px;
    flex-wrap: wrap;
    margin-top: 6px;
  }

  @media (max-width: 759px) {
    .commit {
      padding: 24px 18px 28px;
      scroll-margin-top: calc(var(--bar-h) + 40px);
    }
  }
</style>
