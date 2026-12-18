<script lang="ts">
  import type { Branch, RebaseState, Status } from "$lib/api";
  import { middleTruncate, repoName } from "$lib/text";
  import { getRepoTab } from "$lib/repo/context";
  import { jobCenter } from "$lib/jobs/center.svelte";
  import { jobLine, stripView } from "$lib/jobs/strip";
  import ContextMenu from "./ContextMenu.svelte";
  import Icon from "./Icon.svelte";

  const { nav, commands } = getRepoTab();

  let {
    path,
    root,
    status,
    branchName,
    currentBranch,
    branchesLoaded,
    hasRemote = true,
    rebasing,
    merging,
    can,
    busy,
    sideOpen = false,
    picking = false,
    branchPill = $bindable(),
    onsidebar = commands?.toggleSidebar,
    lastAction,
    nextRedo,
    onopenother,
    onnewbranch = nav?.newBranchFromDetached ?? (() => {}),
    onpickbranch = commands?.pickBranch ?? (() => {}),
    onfetch = commands?.runFetch ?? (() => {}),
    onpull = commands?.runPull ?? (() => {}),
    onpush = commands?.runPush ?? (() => {}),
    onstash = commands?.runStash ?? (() => {}),
    onundo = commands?.runUndo ?? (() => {}),
    onredo = commands?.runRedo ?? (() => {}),
  }: {
    /** The path the tab opened, named while the repo isn't open yet. */
    path: string;
    root: string | null;
    status: Status | null;
    branchName: string;
    currentBranch: Branch | null;
    /** The branch list has been read: until then the pill's and the buttons' counts aren't known, and
     *  drawing them without would move every button when the counts arrive. */
    branchesLoaded: boolean;
    hasRemote?: boolean;
    rebasing: RebaseState | null;
    merging: boolean;
    /** Which of the toolbar's commands can run now (the same rules as their keys and the palette). */
    can: { fetch: boolean; pull: boolean; push: boolean; stash: boolean; undo: boolean; redo: boolean; switchBranch?: boolean; sidebar?: boolean };
    busy: boolean;
    /** The sidebar drawer of a narrow window is open. */
    sideOpen?: boolean;
    /** The branch picker is open, under `branchPill`. */
    picking?: boolean;
    branchPill?: HTMLElement;
    onsidebar?: () => void;
    lastAction: string | null;
    nextRedo: string | null;
    onopenother: () => void;
    /** "Create branch…" on a detached HEAD. */
    onnewbranch?: () => void;
    onpickbranch?: () => void;
    onfetch?: () => void;
    onpull?: () => void;
    onpush?: () => void;
    onstash?: () => void;
    onundo?: () => void;
    onredo?: () => void;
  } = $props();

  let more = $state<{ x: number; y: number } | null>(null);

  /** A failure still to look at, shown here while the strip floats. */
  const failed = $derived.by(() => {
    const lead = stripView(jobCenter.jobs, null)?.lead;
    return lead?.state === "failed" ? lead : null;
  });

  // Sync B: the next step lights up; diverged, Push is outlined since git refuses it before a pull.
  const behind = $derived(currentBranch?.upstream ? currentBranch.behind : 0);
  const ahead = $derived(currentBranch?.upstream ? currentBranch.ahead : 0);
  const publish = $derived(!!currentBranch && !currentBranch.upstream);
  const pushLit = $derived(publish ? (can.push && hasRemote ? "pri" : "") : ahead ? (behind ? "outline" : "pri") : "");

  function openMore(event: MouseEvent) {
    const r = (event.currentTarget as HTMLElement).getBoundingClientRect();
    more = { x: r.left, y: r.bottom + 2 };
  }
</script>

<header class="tb">
  {#if can.sidebar && onsidebar}
    <button
      class="pill side"
      class:on={sideOpen}
      aria-label="Sidebar"
      aria-expanded={sideOpen}
      title="Branches, remotes, stashes (Ctrl+Shift+B)"
      onclick={onsidebar}><Icon name="sidebar" /></button
    >
  {/if}
  <button class="pill repo" aria-label="Open repository…" title={root ? `${root} · open another…` : "Open a repository"} onclick={onopenother}>
    <Icon name="repo" />
    <span class="nm">{repoName(root ?? path)}</span>
    <span class="ab"><Icon name="caret" /></span>
  </button>
  {#if root && status && branchesLoaded}
    {#if rebasing}
      <span class="pill br" title="Rebasing {rebasing.branch} onto {rebasing.onto}">
        <Icon name="branch" />
        <span class="nm">{middleTruncate(rebasing.branch, 44)}</span>
        <span class="ab">· rebasing</span>
      </span>
    {:else if status.head.kind === "detached"}
      <span class="pill warn" bind:this={branchPill} title="Commits made here belong to no branch">
        <Icon name="warning" /> Detached HEAD at {branchName}
        <button class="bare link" disabled={busy} onclick={onnewbranch}>Create branch…</button>
      </span>
    {:else}
      <button
        class="pill br"
        class:on={picking}
        bind:this={branchPill}
        aria-label="Current branch: {branchName}"
        aria-haspopup="dialog"
        aria-expanded={picking}
        title="Current branch: {branchName}{currentBranch?.upstream ? ` · tracks ${currentBranch.upstream}` : ' · not published'} · switch branch (Ctrl+Shift+K)"
        disabled={!can.switchBranch}
        onclick={onpickbranch}
      >
        <Icon name="branch" />
        <span class="nm">{middleTruncate(branchName, 44)}</span>
        {#if currentBranch && (currentBranch.ahead || currentBranch.behind || currentBranch.upstream)}
          <span class="ab counts" title="Ahead / behind {currentBranch.upstream}"
            ><span class:up={currentBranch.ahead > 0}><Icon name="kUp" />{currentBranch.ahead}</span>
            <span class:down={currentBranch.behind > 0}><Icon name="kDown" />{currentBranch.behind}</span></span
          >
        {/if}
        {#if merging}<span class="ab">· merging</span>{/if}
        <span class="ab"><Icon name="caret" /></span>
      </button>
    {/if}
    <button class="tuckable" disabled={!can.fetch} title="Fetch all remotes (Ctrl+Shift+F)" onclick={onfetch}
      ><Icon name="kDown" /><span class="lbl">Fetch</span></button
    >
    <button
      class:pri={behind > 0}
      disabled={!can.pull}
      title={currentBranch?.upstream ? `Pull from ${currentBranch.upstream} (Ctrl+Shift+L)` : "No upstream configured"}
      onclick={onpull}
    >
      <Icon name="pull" /><span class="run"
        ><span class="lbl">Pull</span>{#if behind}<span class="ab"><Icon name="kDown" />{behind}</span>{/if}</span
      >
    </button>
    <button
      class={pushLit}
      disabled={!can.push}
      title={publish
        ? "Publish this branch: push it and set its upstream (Ctrl+Shift+P)"
        : pushLit === "outline"
          ? "Push (Ctrl+Shift+P) · pull first: the remote has commits you don't"
          : "Push (Ctrl+Shift+P)"}
      onclick={onpush}
    >
      <Icon name="push" /><span class="run"
        ><span class="lbl">{publish ? "Publish" : "Push"}</span>{#if ahead}<span class="ab"
            ><Icon name="kUp" />{ahead}</span
          >{/if}</span
      >
    </button>
    <button class="tuckable" disabled={!can.stash} title="Stash uncommitted changes" onclick={onstash}
      ><Icon name="stash" /><span class="lbl">Stash…</span></button
    >
    <span class="sp"></span>
    {#if failed}
      <button class="failed" title="{jobLine(failed)} · show its log" onclick={() => jobCenter.show(failed.id)}
        ><Icon name="warning" /><span>{failed.title.split(" ")[0]}</span></button
      >
    {/if}
    <button class="pill more" aria-label="More actions" title="Open another repository, fetch, stash" onclick={openMore}><Icon name="more" /></button>
    <button class="pill undo" disabled={!can.undo} title="Undo the last action (Ctrl+Z)" onclick={onundo}>
      <Icon name="undo" /><span class="run"
        ><span class="lbl">Undo{lastAction ? `: ${lastAction}` : ""}</span> <span class="k" aria-hidden="true">Ctrl+Z</span></span
      >
    </button>
    <button class="pill" disabled={!can.redo} title={nextRedo ? `Redo: ${nextRedo} (Ctrl+Y)` : "Redo (Ctrl+Y)"} aria-label="Redo" onclick={onredo}><Icon name="redo" /></button>
  {/if}
</header>

{#if more}
  <ContextMenu
    x={more.x}
    y={more.y}
    items={[
      { label: "Open another repository…", run: onopenother },
      { label: "Fetch all remotes", hint: "Ctrl+Shift+F", disabled: !can.fetch, run: onfetch },
      { label: "Stash uncommitted changes…", disabled: !can.stash, run: onstash },
    ]}
    onclose={() => (more = null)}
  />
{/if}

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
    container-type: inline-size;
    /* R14: labels give way to icons (counts stay), repo picker goes, then Fetch/Stash fold into ⋯. */
    transition: height var(--fold);
  }
  .pill {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: 27px;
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
    padding-block: 4px;
    margin-block: -4px;
  }
  .repo {
    flex-shrink: 4;
    font-weight: 600;
    max-width: 220px;
  }
  .lbl,
  .run,
  .counts {
    width: auto;
    overflow-x: clip;
    white-space: nowrap;
    opacity: 1;
    visibility: visible;
    transition:
      width var(--fold),
      margin var(--fold),
      opacity var(--fold),
      visibility 0s;
  }
  .repo,
  .tuckable {
    width: auto;
    overflow-x: clip;
    opacity: 1;
    visibility: visible;
    transition:
      width var(--fold),
      padding var(--fold),
      border-width var(--fold),
      margin var(--fold),
      opacity var(--fold),
      visibility 0s,
      translate 0.16s ease-out,
      background-color 80ms,
      color 80ms,
      border-color 80ms;
  }
  .br {
    font-weight: 600;
    max-width: 420px;
    overflow: hidden;
  }
  .br:disabled {
    color: inherit;
  }
  .br.on {
    border-color: var(--l0);
  }
  .br .ab {
    font-weight: 400;
  }
  .br .up {
    color: var(--add-ink);
  }
  .br .down {
    color: var(--bad-ink);
  }
  .warn {
    background: var(--warn);
    color: var(--warn-ink);
    border-color: transparent;
  }
  .undo {
    max-width: 380px;
  }
  .undo .run {
    min-width: 0;
  }
  .undo .lbl {
    overflow: hidden;
    text-overflow: ellipsis;
    padding-block: 4px;
    margin-block: -4px;
  }
  .pill .k {
    flex: none;
    font: 10.5px var(--mono);
    border: 1px solid var(--line);
    border-radius: 3px;
    padding: 0 4px;
    background: var(--panel);
  }
  .pri .ab,
  .outline .ab {
    color: inherit;
    font-weight: 700;
  }
  .more,
  .failed {
    overflow-x: clip;
    width: 0;
    min-width: 0;
    padding-inline: 0;
    border-inline-width: 0;
    margin-right: -6px;
    opacity: 0;
    visibility: hidden;
    pointer-events: none;
    transition:
      width var(--fold),
      padding var(--fold),
      border-width var(--fold),
      margin var(--fold),
      opacity var(--fold),
      visibility 0s var(--fold),
      translate 0.16s ease-out,
      background-color 80ms,
      color 80ms,
      border-color 80ms;
  }
  .failed {
    color: var(--bad-ink);
  }
  .side.on {
    background: var(--sel);
  }
  @container (max-width: 819px) {
    .tuckable > .lbl,
    .run:not(:has(.ab)) {
      width: 0;
      margin-left: -5px;
      opacity: 0;
      visibility: hidden;
      transition:
        width var(--fold),
        margin var(--fold),
        opacity var(--fold),
        visibility 0s var(--fold);
    }
    .run:has(.ab) > .lbl {
      width: 0;
      margin-right: -5px;
      opacity: 0;
      visibility: hidden;
      transition:
        width var(--fold),
        margin var(--fold),
        opacity var(--fold),
        visibility 0s var(--fold);
    }
    .undo .run {
      width: 0;
      margin-left: -6px;
      opacity: 0;
      visibility: hidden;
      transition:
        width var(--fold),
        margin var(--fold),
        opacity var(--fold),
        visibility 0s var(--fold);
    }
  }
  @container (max-width: 639px) {
    .repo {
      width: 0;
      min-width: 0;
      padding-inline: 0;
      border-inline-width: 0;
      margin-right: -6px;
      opacity: 0;
      visibility: hidden;
      pointer-events: none;
      transition:
        width var(--fold),
        padding var(--fold),
        border-width var(--fold),
        margin var(--fold),
        opacity var(--fold),
        visibility 0s var(--fold),
        translate 0.16s ease-out,
        background-color 80ms,
        color 80ms,
        border-color 80ms;
    }
  }
  @container (max-width: 479px) {
    .counts {
      width: 0;
      margin-right: -6px;
      opacity: 0;
      visibility: hidden;
      transition:
        width var(--fold),
        margin var(--fold),
        opacity var(--fold),
        visibility 0s var(--fold);
    }
    .tuckable {
      width: 0;
      min-width: 0;
      padding-inline: 0;
      border-inline-width: 0;
      margin-right: -6px;
      opacity: 0;
      visibility: hidden;
      pointer-events: none;
      transition:
        width var(--fold),
        padding var(--fold),
        border-width var(--fold),
        margin var(--fold),
        opacity var(--fold),
        visibility 0s var(--fold),
        translate 0.16s ease-out,
        background-color 80ms,
        color 80ms,
        border-color 80ms;
    }
    .more {
      width: auto;
      padding-inline: 9px;
      border-inline-width: 1px;
      margin-right: 0;
      opacity: 1;
      visibility: visible;
      pointer-events: auto;
      transition:
        width var(--fold),
        padding var(--fold),
        border-width var(--fold),
        margin var(--fold),
        opacity var(--fold),
        visibility 0s,
        translate 0.16s ease-out,
        background-color 80ms,
        color 80ms,
        border-color 80ms;
    }
  }
  @media (max-height: 479px) {
    .failed {
      width: auto;
      padding-inline: 9px;
      border-inline-width: 1px;
      margin-right: 0;
      opacity: 1;
      visibility: visible;
      pointer-events: auto;
      transition:
        width var(--fold),
        padding var(--fold),
        border-width var(--fold),
        margin var(--fold),
        opacity var(--fold),
        visibility 0s,
        translate 0.16s ease-out,
        background-color 80ms,
        color 80ms,
        border-color 80ms;
    }
  }
  @media (max-height: 399px) {
    .tb {
      height: 32px;
    }
  }
</style>
