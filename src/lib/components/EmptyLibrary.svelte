<script lang="ts">
  import { SvelteSet } from "svelte/reactivity";
  import { libraryFindRepos, type AddRepoEntry, type FoundRepos } from "$lib/api";
  import { andList, plural } from "$lib/text";
  import Icon from "./Icon.svelte";

  let {
    active = true,
    unreadable = false,
    scanning = false,
    onadd,
    onopen,
    onscan,
    onclone,
    onerror,
  }: {
    /** The Library is the shown tab: the disk is searched the first time it is. */
    active?: boolean;
    /** The Library's file can't be read: nothing can be added until it is repaired. */
    unreadable?: boolean;
    scanning?: boolean;
    onadd: (entries: AddRepoEntry[]) => void;
    onopen: () => void;
    onscan: () => void;
    onclone: () => void;
    onerror: (message: string) => void;
  } = $props();

  let found = $state.raw<FoundRepos | null>(null);
  let searching = $state(false);
  const off = new SvelteSet<string>();
  const picked = $derived((found?.repos ?? []).filter((r) => !off.has(r.path)));

  let asked = false;
  $effect(() => {
    if (active && !unreadable && !asked) {
      asked = true;
      searching = true;
      libraryFindRepos()
        .then(
          (f) => (found = f),
          (err) => onerror(String(err)),
        )
        .finally(() => (searching = false));
    }
  });

  function toggleAll() {
    const all = picked.length === found?.repos.length;
    off.clear();
    if (all) {
      found?.repos.forEach((r) => off.add(r.path));
    }
  }
</script>

<div class="none">
  {#if found?.repos.length}
    <h1>Found {plural(found.repos.length, "repository", "repositories")} on this PC</h1>
    <p>In {andList(found.places)}. Nothing is moved or changed.</p>
    <ul aria-label="Repositories found">
      {#each found.repos as repo (repo.path)}
        <li>
          <label title={repo.path}>
            <input
              type="checkbox"
              checked={!off.has(repo.path)}
              onchange={(e) => (e.currentTarget.checked ? off.delete(repo.path) : off.add(repo.path))}
            />
            <b>{repo.name}</b>
            <span class="at">{repo.shown}</span>
          </label>
        </li>
      {/each}
    </ul>
    <div class="acts">
      <button
        type="button"
        class="pri"
        disabled={!picked.length}
        onclick={() => onadd(picked.map((r) => ({ path: r.path, folderPath: null, name: r.name })))}>Add {plural(picked.length, "repository", "repositories")}</button
      >
      <button type="button" disabled={scanning} onclick={onscan}>{scanning ? "Scanning…" : "Scan another folder…"}</button>
      <button type="button" onclick={onclone}>Clone…</button>
      {#if found.repos.length > 1}
        <button type="button" class="link" onclick={toggleAll}>{picked.length === found.repos.length ? "Untick all" : "Tick all"}</button>
      {/if}
    </div>
  {:else}
    <h1>{unreadable ? "Nothing to list" : "No repositories yet"}</h1>
    <p>
      {#if unreadable}
        The Library's file can't be read. You can still open a repository.
      {:else if searching}
        Looking for the ones already on this PC…
      {:else}
        Add one you have, scan a folder for them, or clone one.
      {/if}
    </p>
    <div class="acts">
      <button type="button" class="pri" onclick={onopen}><Icon name="add" />Open repository…</button>
      {#if !unreadable}
        <button type="button" disabled={scanning} onclick={onscan}>{scanning ? "Scanning…" : "Scan a folder…"}</button>
        <button type="button" onclick={onclone}>Clone…</button>
      {/if}
    </div>
  {/if}
</div>

<style>
  .none {
    flex: 1;
    min-height: 0;
    box-sizing: border-box;
    width: 100%;
    max-width: 850px;
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: clamp(14px, 4vh, 32px) clamp(12px, 3vw, 42px);
  }
  h1 {
    margin: 0;
    font-size: 17px;
    font-weight: 600;
  }
  p {
    margin: 0;
    color: var(--muted);
  }
  ul {
    min-height: 60px;
    overflow: auto;
    margin: 8px 0 0;
    padding: 0;
    list-style: none;
  }
  li {
    border-bottom: 1px solid var(--line);
  }
  label {
    display: grid;
    grid-template-columns: auto minmax(90px, 1fr) minmax(0, 3.5fr);
    align-items: center;
    gap: 8px;
    padding: 7px 4px;
  }
  label:hover {
    background: var(--hover);
  }
  input {
    margin: 0;
  }
  b,
  .at {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  b {
    font-weight: 600;
  }
  .at {
    color: var(--muted);
  }
  .acts {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
    margin-top: 8px;
  }
  .link {
    margin-left: 6px;
  }
</style>
