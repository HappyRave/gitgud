<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import { remoteRepos, type HostLogin, type HostRepos, type RepoHost } from "$lib/api";
  import { epoch, matching } from "$lib/remoteRepos";
  import { age } from "$lib/time";

  let {
    query,
    disabled = false,
    onpick,
  }: {
    /** The URL field: filters the list when it holds search words, marks the repo it names otherwise. */
    query: string;
    disabled?: boolean;
    onpick: (url: string) => void;
  } = $props();

  const NAMES: Record<RepoHost, string> = { github: "GitHub", bitbucket: "Bitbucket" };
  const HOSTS = (Object.keys(NAMES) as RepoHost[]).map((host) => ({ host, name: NAMES[host] }));

  type HostState = { kind: "loading" } | { kind: "done"; list: HostRepos } | { kind: "failed"; message: string };
  let states = $state<Record<RepoHost, HostState>>({ github: { kind: "loading" }, bitbucket: { kind: "loading" } });
  const gen: Record<RepoHost, number> = { github: 0, bitbucket: 0 };
  let mounted = true;
  onDestroy(() => {
    mounted = false;
  });

  async function load(host: RepoHost, login: HostLogin) {
    const mine = ++gen[host];
    states[host] = { kind: "loading" };
    try {
      const list = await remoteRepos(host, login);
      if (mounted && mine === gen[host]) {
        states[host] = { kind: "done", list };
      }
    } catch (err) {
      if (mounted && mine === gen[host]) {
        states[host] = { kind: "failed", message: String(err) };
      }
    }
  }

  onMount(() => {
    for (const h of HOSTS) {
      void load(h.host, "saved");
    }
  });

  const listed = $derived(Object.values(states).flatMap((s) => (s.kind === "done" ? [s.list] : [])));
  const rows = $derived(matching(listed, query));
  const any = $derived(listed.some((l) => l.repos.length > 0));
  const picked = $derived(query.trim());
</script>

<div class="repos">
  <div class="hosts">
    {#each HOSTS as h (h.host)}
      {@const s = states[h.host]}
      <span class="host">
        <b>{h.name}</b>
        {#if s.kind === "loading"}
          <span class="ab">loading…</span>
        {:else if s.kind === "failed"}
          <span class="bad">{s.message}</span>
          <button type="button" class="link" onclick={() => load(h.host, "saved")}>Retry</button>
        {:else if s.list.access === "listed"}
          <span class="ab">{s.list.account} · {s.list.repos.length}</span>
        {:else if s.list.access === "signedOut"}
          <button type="button" class="link" onclick={() => load(h.host, "ask")}>Sign in</button>
        {:else}
          <span class="bad">{s.list.account}'s saved login was refused</span>
          <button type="button" class="link" onclick={() => load(h.host, "replace")}>Sign in again</button>
        {/if}
      </span>
    {/each}
  </div>

  {#if rows.length > 0}
    <ul class="list" aria-label="Your repositories">
      {#each rows as r (r.host + r.fullName)}
        {@const slash = r.fullName.indexOf("/")}
        <li><button
          type="button"
          class="row"
          class:sel={picked === r.httpsUrl || picked === r.sshUrl}
          {disabled}
          title={r.description || r.fullName}
          onclick={() => onpick(r.httpsUrl)}
        >
          <span class="name"><span class="ab">{r.fullName.slice(0, slash + 1)}</span>{r.fullName.slice(slash + 1)}</span>
          {#if !r.private}<span class="tag">public</span>{/if}
          <span class="ab">{NAMES[r.host]}</span>
          <span class="ab when">{r.updated ? age(epoch(r.updated)) : ""}</span>
        </button></li>
      {/each}
    </ul>
  {:else if any}
    <p class="ab none">No repository matches “{query.trim()}”.</p>
  {/if}
</div>

<style>
  .repos {
    display: grid;
    gap: 4px;
  }
  .hosts {
    display: flex;
    flex-wrap: wrap;
    gap: 4px 14px;
    font-size: 12px;
  }
  .host {
    display: flex;
    gap: 5px;
    align-items: baseline;
    min-width: 0;
  }
  .bad {
    color: var(--bad-ink);
  }
  .link {
    padding: 0;
    border: 0;
    background: none;
    color: var(--l0);
    cursor: default;
    font: inherit;
  }
  .link:hover {
    text-decoration: underline;
  }
  .list {
    margin: 0;
    padding: 0;
    list-style: none;
    max-height: 168px;
    overflow-y: auto;
    border: 1px solid var(--line);
    border-radius: 6px;
    background: var(--bg);
  }
  .row {
    display: flex;
    gap: 8px;
    align-items: baseline;
    width: 100%;
    height: var(--row-h-sm);
    padding: 0 8px;
    border: 0;
    border-radius: 0;
    background: none;
    color: inherit;
    text-align: left;
    font-size: 12px;
    cursor: default;
  }
  .row:hover:not(:disabled) {
    background: var(--hover);
  }
  .row.sel {
    background: var(--sel);
  }
  .name {
    flex: 1;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .tag {
    padding: 0 5px;
    border-radius: 3px;
    background: var(--add);
    color: var(--add-ink);
    font-size: 11px;
  }
  .when {
    width: 32px;
    text-align: right;
  }
  .none {
    margin: 0;
    font-size: 12px;
  }
</style>
