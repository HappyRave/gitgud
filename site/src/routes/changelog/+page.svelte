<script lang="ts">
  import type { Row } from "$lib/content";
  import { formatDate } from "$lib/release";
  import Shell from "$lib/components/Shell.svelte";

  let { data } = $props();

  const anchor = (tag: string) => tag.replace(/[^\w-]/g, "-");
  const rows = $derived(
    data.releases.map((r, i): Row => ({ id: anchor(r.tag), title: r.summary || r.name, hash: r.tag, refs: i === 0 ? [["latest", 0]] : undefined })),
  );
</script>

<svelte:head>
  <title>gitgud · Changelog</title>
  <meta name="description" content="What changed in each gitgud release." />
</svelte:head>

<Shell active="changelog" latest={data.latest} {rows} pane="Releases">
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
</Shell>

<style>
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
