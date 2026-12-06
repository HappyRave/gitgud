<script lang="ts">
  import { onMount, tick } from "svelte";
  import { SvelteSet } from "svelte/reactivity";
  import { lfsLocksInPush, openExternalUrl, pushInfo, type LfsLock, type PushInfo } from "$lib/api";
  import Dialog from "./Dialog.svelte";
  import Icon from "./Icon.svelte";

  let {
    repoId,
    initialForce = false,
    locksSupported = false,
    busy = false,
    onpush,
    oncancel,
  }: {
    repoId: number;
    /** Pre-enables `--force-with-lease` when opened from the Done panel. */
    initialForce?: boolean;
    locksSupported?: boolean;
    busy?: boolean;
    onpush: (opts: {
      remote: string;
      branch: string;
      remoteBranch: string;
      setUpstream: boolean;
      forceWithLease: boolean;
      unlockPaths: string[];
    }) => void;
    oncancel: () => void;
  } = $props();

  let info = $state<PushInfo | null>(null);
  let error = $state<string | null>(null);
  let remote = $state("");
  let remoteBranch = $state("");
  let setUpstream = $state(false);
  let forceWithLease = $state(false);
  let pushLocks = $state<LfsLock[]>([]);
  const unlockSelection = new SvelteSet<string>();
  let cancelButton = $state<HTMLButtonElement | null>(null);
  let pushButton = $state<HTMLButtonElement | null>(null);

  /** Taken per remote picked: a slower answer for an earlier pick is dropped. */
  let loadSeq = 0;

  function load(targetRemote?: string) {
    const mine = ++loadSeq;
    error = null;
    pushInfo(repoId, targetRemote).then(
      async (res) => {
        if (mine !== loadSeq) {
          return;
        }
        info = res;
        remote = res.remote ?? res.remotes[0] ?? "";
        remoteBranch = res.remoteBranch;
        setUpstream = !res.upstream;
        forceWithLease = initialForce || res.needsForce;
        if (locksSupported && remote) {
          lfsLocksInPush(repoId, remote, remoteBranch.trim() || res.branch, res.branch)
            .then((locks) => {
              if (mine !== loadSeq) {
                return;
              }
              pushLocks = locks;
              unlockSelection.clear();
              for (const l of locks) {
                unlockSelection.add(l.path);
              }
            })
            .catch((err) => {
              console.error("locks in push:", err);
              if (mine === loadSeq) {
                pushLocks = [];
              }
            });
        }
        await tick();
        if (mine !== loadSeq) {
          return;
        }
        if (forceWithLease) {
          cancelButton?.focus();
        } else {
          pushButton?.focus();
        }
      },
      (err) => {
        if (mine === loadSeq) {
          error = String(err);
        }
      },
    );
  }

  onMount(() => {
    forceWithLease = initialForce;
    load();
  });

  function toggleUnlock(path: string) {
    if (unlockSelection.has(path)) {
      unlockSelection.delete(path);
    } else {
      unlockSelection.add(path);
    }
  }

  function submit() {
    if (!info || !remote || busy) {
      return;
    }
    onpush({
      remote,
      branch: info.branch,
      remoteBranch: remoteBranch.trim() || info.branch,
      setUpstream,
      forceWithLease,
      unlockPaths: pushLocks.filter((l) => unlockSelection.has(l.path)).map((l) => l.path),
    });
  }
</script>

<Dialog title={info ? (info.upstream ? `Push ${info.branch}` : `Publish ${info.branch}`) : "Push"} width={500} {oncancel}>
  {#if error}
    <p role="alert" class="flag bad">{error}</p>
  {:else if !info}
    <p class="ab">Checking commits to push…</p>
  {:else if info.remotes.length === 0}
    <p class="flag bad">No remote configured in this repository.</p>
  {:else}
    <div class="row">
      <label>
        <span class="ab">Remote</span>
        <select
          aria-label="Remote"
          value={remote}
          onchange={(e) => load((e.currentTarget as HTMLSelectElement).value)}
        >
          {#each info.remotes as r (r)}
            <option value={r}>{r}</option>
          {/each}
        </select>
      </label>
      <label class="grow">
        <span class="ab">Target branch on {remote}</span>
        <input type="text" aria-label="Target branch" bind:value={remoteBranch} />
      </label>
    </div>

    {#if info.behind > 0}
      <div class="flag bad">
        <b>{info.upstream ?? `${remote}/${remoteBranch}`}</b> has <b>{info.behind}</b>
        {info.behind === 1 ? "commit" : "commits"} not on <b>{info.branch}</b>. Force-pushing with lease replaces them on the remote.
      </div>
    {/if}

    {#if info.ahead === 0 && !forceWithLease}
      <p class="ok"><Icon name="check" /> Nothing new to push ({info.upstream ?? `${remote}/${remoteBranch}`} is up to date).</p>
    {:else if info.ahead > 0}
      <p class="ab">
        {info.ahead} {info.ahead === 1 ? "commit" : "commits"} to send to <b>{remote}/{remoteBranch}</b>:
      </p>
      <ul class="commits">
        {#each info.commits.slice(0, 8) as c (c.shortId)}
          <li><code>{c.shortId}</code> {c.subject}</li>
        {/each}
        {#if info.ahead > 8}
          <li class="ab">and {info.ahead - 8} more…</li>
        {/if}
      </ul>
    {/if}

    <div class="checks">
      {#if !info.upstream}
        <label class="chk">
          <input type="checkbox" bind:checked={setUpstream} />
          <span>Set upstream tracking (<code>--set-upstream</code>)</span>
        </label>
      {/if}
      {#if initialForce || info.needsForce}
        <label class="chk">
          <input type="checkbox" bind:checked={forceWithLease} />
          <span>Force-push safely (<code>--force-with-lease</code>)</span>
        </label>
      {/if}
      {#if pushLocks.length > 0}
        <div class="locklist" aria-label="LFS locks in push">
          <div class="ab">Unlock LFS files after push:</div>
          {#each pushLocks as lock (lock.path)}
            <label class="chk">
              <input
                type="checkbox"
                checked={unlockSelection.has(lock.path)}
                onchange={() => toggleUnlock(lock.path)}
              />
              <span>Unlock <code>{lock.path}</code></span>
            </label>
          {/each}
        </div>
      {/if}
    </div>
  {/if}

  {#snippet footer()}
    {#if info?.prUrl}
      <button type="button" onclick={() => info?.prUrl && openExternalUrl(info.prUrl).catch((err) => (error = String(err)))}>Open Pull Request <Icon name="external" /></button>
    {:else}
      <span class="ab">Can't be undone remotely</span>
    {/if}
    <span class="sp"></span>
    <button bind:this={cancelButton} onclick={oncancel}>Cancel <span class="k">Esc</span></button>
    <button
      class="pri"
      class:bad={forceWithLease}
      bind:this={pushButton}
      disabled={!info || !remote || busy || (info.ahead === 0 && !forceWithLease)}
      onclick={submit}
    >
      {forceWithLease ? "Force-push with lease" : info?.upstream ? "Push" : "Publish branch"}
    </button>
  {/snippet}
</Dialog>

<style>
  .row {
    display: flex;
    gap: 8px;
  }
  label {
    display: grid;
    gap: 3px;
  }
  .grow {
    flex: 1;
  }
  select {
    font: inherit;
    color: var(--fg);
    background: var(--bg);
    border: 1px solid var(--line);
    border-radius: 5px;
    padding: 5px 8px;
  }
  p {
    margin: 0;
  }
  .commits {
    margin: 0;
    padding-left: 16px;
    font-size: 12px;
    max-height: 150px;
    overflow-y: auto;
  }
  .commits li {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .checks {
    display: grid;
    gap: 4px;
  }
  .chk {
    display: flex;
    gap: 6px;
    align-items: center;
  }
  .sp {
    flex: 1;
  }
</style>
