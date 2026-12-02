<script lang="ts">
  import type { Branch, RebaseState, Status } from "$lib/api";
  import { middleTruncate, repoName } from "$lib/text";
  import Icon from "./Icon.svelte";

  let {
    path,
    root,
    status,
    branchName,
    currentBranch,
    rebasing,
    merging,
    can,
    busy,
    lastAction,
    nextRedo,
    onopenother,
    onnewbranch,
    onfetch,
    onpull,
    onpush,
    onstash,
    onundo,
    onredo,
  }: {
    /** The path the tab opened, named while the repo isn't open yet. */
    path: string;
    root: string | null;
    status: Status | null;
    branchName: string;
    currentBranch: Branch | null;
    rebasing: RebaseState | null;
    merging: boolean;
    /** Which of the toolbar's commands can run now (the same rules as their keys and the palette). */
    can: { fetch: boolean; pull: boolean; push: boolean; stash: boolean; undo: boolean; redo: boolean };
    busy: boolean;
    lastAction: string | null;
    nextRedo: string | null;
    onopenother: () => void;
    /** "Create branch…" on a detached HEAD. */
    onnewbranch: () => void;
    onfetch: () => void;
    onpull: () => void;
    onpush: () => void;
    onstash: () => void;
    onundo: () => void;
    onredo: () => void;
  } = $props();
</script>

<header class="tb">
  <button class="pill repo" aria-label="Open repository…" title={root ? `${root} · open another…` : "Open a repository"} onclick={onopenother}>
    <Icon name="repo" />
    <span class="nm">{repoName(root ?? path)}</span>
    <span class="ab"><Icon name="caret" /></span>
  </button>
  {#if root && status}
    {#if rebasing}
      <span class="pill br" title="Rebasing {rebasing.branch} onto {rebasing.onto}">
        <Icon name="branch" />
        <span class="nm">{middleTruncate(rebasing.branch, 44)}</span>
        <span class="ab">· rebasing</span>
      </span>
    {:else if status.head.kind === "detached"}
      <span class="pill warn" title="Commits made here belong to no branch">
        <Icon name="warning" /> Detached HEAD at {branchName}
        <button class="bare link" disabled={busy} onclick={onnewbranch}>Create branch…</button>
      </span>
    {:else}
      <span class="pill br" title="Current branch: {branchName}">
        <Icon name="branch" />
        <span class="nm">{middleTruncate(branchName, 44)}</span>
        {#if currentBranch && (currentBranch.ahead || currentBranch.behind || currentBranch.upstream)}
          <span class="ab" title="Ahead / behind {currentBranch.upstream}"
            ><Icon name="kUp" />{currentBranch.ahead} <Icon name="kDown" />{currentBranch.behind}</span
          >
        {/if}
        {#if merging}<span class="ab">· merging</span>{/if}
      </span>
    {/if}
    <button disabled={!can.fetch} title="Fetch all remotes (Ctrl+Shift+F)" onclick={onfetch}><Icon name="kDown" /> Fetch</button>
    <button
      disabled={!can.pull}
      title={currentBranch?.upstream ? `Pull from ${currentBranch.upstream} (Ctrl+Shift+L)` : "No upstream configured"}
      onclick={onpull}
    >
      <Icon name="pull" /> Pull{#if currentBranch?.behind}<span class="ab"><Icon name="kDown" />{currentBranch.behind}</span>{/if}
    </button>
    <button disabled={!can.push} title="Push (Ctrl+Shift+P)" onclick={onpush}>
      <Icon name="push" /> Push{#if currentBranch?.ahead}<span class="ab"><Icon name="kUp" />{currentBranch.ahead}</span>{/if}
    </button>
    <button disabled={!can.stash} title="Stash uncommitted changes" onclick={onstash}>Stash…</button>
    <span class="sp"></span>
    <button class="pill undo" disabled={!can.undo} title="Undo the last action (Ctrl+Z)" onclick={onundo}>
      <Icon name="undo" /> Undo{lastAction ? `: ${lastAction}` : ""}
      <span class="k" aria-hidden="true">Ctrl+Z</span>
    </button>
    <button class="pill" disabled={!can.redo} title={nextRedo ? `Redo: ${nextRedo} (Ctrl+Y)` : "Redo (Ctrl+Y)"} aria-label="Redo" onclick={onredo}><Icon name="redo" /></button>
  {/if}
</header>

<style>
  .tb {
    display: flex;
    align-items: center;
    gap: 6px;
    height: 40px;
    padding: 0 10px;
    background: var(--panel);
    border-bottom: 1px solid var(--line);
    flex: none;
    min-width: 0;
  }
  .pill {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: 26px;
    padding: 0 9px;
    border: 1px solid var(--line);
    border-radius: 6px;
    background: var(--bg);
    white-space: nowrap;
    min-width: 0;
  }
  .pill .nm {
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .repo {
    font-weight: 600;
    max-width: 220px;
  }
  .br {
    font-weight: 600;
    max-width: 420px;
    overflow: hidden;
  }
  .br .ab {
    font-weight: 400;
  }
  .warn {
    background: var(--warn);
    color: var(--warn-ink);
    border-color: transparent;
  }
  .undo {
    max-width: 380px;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .pill .k {
    font: 10.5px var(--mono);
    border: 1px solid var(--line);
    border-radius: 3px;
    padding: 0 4px;
    background: var(--panel);
  }
  .sp {
    flex: 1;
  }
  .link {
    all: unset;
    color: var(--l0);
    cursor: default;
  }
  .link:hover {
    text-decoration: underline;
  }
</style>
