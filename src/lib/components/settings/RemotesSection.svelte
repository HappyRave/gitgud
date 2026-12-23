<script lang="ts">
  import { onMount } from "svelte";
  import { remoteAdd, remoteList, remoteRemove, remoteRename, remoteSetUrl, type RemoteInfo } from "$lib/api";
  import { Action } from "./action.svelte";

  let {
    repoId,
    onerror,
  }: {
    repoId: number;
    onerror: (message: string | null) => void;
  } = $props();

  let remotes = $state<RemoteInfo[] | null>(null);
  let loadError = $state<string | null>(null);
  let drafts = $state<Record<string, { name: string; url: string; pushUrl: string }>>({});
  let removing = $state<string | null>(null);
  let newName = $state("");
  let newUrl = $state("");
  const action = new Action((m) => onerror(m));

  /** Shows `list`, keeping what is typed for the remotes other than the one just `saved`. */
  function show(list: RemoteInfo[], saved?: string) {
    const typed = new Map((remotes ?? []).filter((r) => r.name !== saved && changed(r)).map((r) => [r.name, drafts[r.name]]));
    loadError = null;
    remotes = list;
    drafts = Object.fromEntries(list.map((r) => [r.name, typed.get(r.name) ?? { name: r.name, url: r.url, pushUrl: r.pushUrl ?? "" }]));
    removing = null;
  }

  const changed = (r: RemoteInfo) => {
    const d = drafts[r.name];
    return !!d && (d.name.trim() !== r.name || d.url.trim() !== r.url || d.pushUrl.trim() !== (r.pushUrl ?? ""));
  };

  function save(r: RemoteInfo) {
    const d = drafts[r.name];
    action.run(async () => {
      let list: RemoteInfo[] | null = null;
      try {
        if (d.url.trim() !== r.url) {
          list = await remoteSetUrl(repoId, r.name, d.url);
        }
        if (d.pushUrl.trim() !== (r.pushUrl ?? "")) {
          list = await remoteSetUrl(repoId, r.name, d.pushUrl, true);
        }
        if (d.name.trim() !== r.name) {
          list = await remoteRename(repoId, r.name, d.name);
        }
      } catch (err) {
        if (list) {
          show(list, r.name);
        }
        throw err;
      }
      if (list) {
        show(list, r.name);
      }
    });
  }

  function add(event: SubmitEvent) {
    event.preventDefault();
    action.run(async () => {
      show(await remoteAdd(repoId, newName, newUrl));
      newName = "";
      newUrl = "";
    });
  }

  onMount(() => {
    remoteList(repoId).then((list) => show(list), (err) => {
      loadError = String(err);
      onerror(loadError);
    });
  });
</script>

<h3>Remotes</h3>
<p class="ab">Where this repository fetches from and pushes to. Changes go to its <span class="mono">.git/config</span>.</p>
{#if loadError && !remotes}
  <p class="err" role="alert">{loadError}</p>
{:else if remotes}
  <ul class="remotes">
    {#each remotes as r (r.name)}
      {@const d = drafts[r.name]}
      <li>
        <div class="row">
          <input type="text" class="name mono" aria-label="Name of {r.name}" bind:value={d.name} spellcheck="false" />
          <input type="text" class="url mono" aria-label="URL of {r.name}" bind:value={d.url} spellcheck="false" />
          <span class="badge" title="How git reaches the server">{r.transport === "other" ? "path" : r.transport.toUpperCase()}</span>
        </div>
        {#if d.pushUrl || r.pushUrl}
          <div class="row push">
            <span class="lbl">push to</span>
            <input type="text" class="url mono" aria-label="Push URL of {r.name}" bind:value={d.pushUrl} spellcheck="false" />
          </div>
        {/if}
        <div class="row acts">
          {#if r.swapped && !changed(r)}
            <button
              type="button"
              disabled={action.running}
              title={r.swapped}
              onclick={() => action.run(async () => show(await remoteSetUrl(repoId, r.name, r.swapped!), r.name))}
            >
              Switch to {r.transport === "ssh" ? "HTTPS" : "SSH"}
            </button>
          {/if}
          <span class="grow"></span>
          {#if removing === r.name}
            <span class="ask">Remove {r.name} and its remote branches?</span>
            <button
              type="button"
              class="pri bad"
              disabled={action.running}
              onclick={() => action.run(async () => show(await remoteRemove(repoId, r.name), r.name))}>Remove</button
            >
            <button type="button" onclick={() => (removing = null)}>Keep</button>
          {:else}
            {#if changed(r)}
              <button type="button" onclick={() => (drafts[r.name] = { name: r.name, url: r.url, pushUrl: r.pushUrl ?? "" })}>Revert</button>
              <button type="button" class="pri" disabled={action.running} onclick={() => save(r)}>Save</button>
            {/if}
            <button type="button" class="bad" onclick={() => (removing = r.name)}>Remove…</button>
          {/if}
        </div>
      </li>
    {:else}
      <li class="ab">No remotes yet.</li>
    {/each}
  </ul>
  <form class="row add" onsubmit={add}>
    <input type="text" class="name mono" placeholder="origin" aria-label="New remote name" bind:value={newName} spellcheck="false" />
    <input type="text" class="url mono" placeholder="git@github.com:you/repo.git" aria-label="New remote URL" bind:value={newUrl} spellcheck="false" />
    <button type="submit" disabled={action.running || !newName.trim() || !newUrl.trim()}>Add remote</button>
  </form>
{:else}
  <div aria-busy="true" aria-label="Reading remotes">
    <ul class="remotes">
      <li>
        <div class="row">
          <span class="skel field name"></span>
          <span class="skel field url"></span>
          <span class="skel" style:width="30px"></span>
        </div>
        <div class="row acts">
          <span class="grow"></span>
          <span class="skel btn" style:width="70px"></span>
        </div>
      </li>
    </ul>
    <div class="row add">
      <span class="skel field name"></span>
      <span class="skel field url"></span>
      <span class="skel btn" style:width="88px"></span>
    </div>
  </div>
{/if}

<style>
  .remotes {
    list-style: none;
    margin: 0 0 10px;
    padding: 0;
    display: grid;
    gap: 8px;
  }
  .remotes > li:not(.ab) {
    display: grid;
    gap: 4px;
    padding: 8px;
    border: 1px solid var(--line);
    border-radius: 6px;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
  }
  .name {
    width: 96px;
    flex: none;
  }
  .url {
    flex: 1;
    min-width: 0;
  }
  .lbl {
    width: 96px;
    flex: none;
    text-align: right;
    color: var(--muted);
    font-size: 11px;
  }
  .ask {
    font-size: 11.5px;
    color: var(--bad-ink);
  }
</style>
