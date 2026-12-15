<script lang="ts">
  import type { Branch, RebaseState, Status } from "$lib/api";
  import { middleTruncate, repoName } from "$lib/text";
  import { ReactiveHold } from "$lib/hold.svelte";
  import { capFit } from "$lib/capFit";
  import { foldX } from "$lib/motion";
  import { getRepoActions } from "$lib/repo/actions.svelte";
  import { screenScale } from "$lib/screenScale.svelte";
  import { jobCenter } from "$lib/jobs/center.svelte";
  import { jobLine, stripView } from "$lib/jobs/strip";
  import { FLOAT_STRIP_BELOW } from "$lib/windowFit";
  import { windowSize } from "$lib/windowSize.svelte";
  import ContextMenu from "./ContextMenu.svelte";
  import Icon from "./Icon.svelte";

  const actions = getRepoActions();
  // The pills' and buttons' heights (CSS px), fitted to their labels at every screen scale.
  const PILL = 26;
  const BUTTON = 24;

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
    onsidebar = actions?.toggleSidebar,
    lastAction,
    nextRedo,
    onopenother,
    onnewbranch = actions?.newBranchFromDetached ?? (() => {}),
    onpickbranch = actions?.pickBranch ?? (() => {}),
    onfetch = actions?.runFetch ?? (() => {}),
    onpull = actions?.runPull ?? (() => {}),
    onpush = actions?.runPush ?? (() => {}),
    onstash = actions?.runStash ?? (() => {}),
    onundo = actions?.runUndo ?? (() => {}),
    onredo = actions?.runRedo ?? (() => {}),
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

  // R14 folds, eased with hysteresis (R15).
  const holds = {
    lbl: new ReactiveHold(820, () => windowSize.width),
    repo: new ReactiveHold(640, () => windowSize.width),
    tuck: new ReactiveHold(480, () => windowSize.width),
    short: new ReactiveHold(400, () => windowSize.height),
    float: new ReactiveHold(FLOAT_STRIP_BELOW, () => windowSize.height),
  };
  /** A failure still to look at, here while the strip floats. */
  const failed = $derived.by(() => {
    const lead = holds.float.value ? stripView(jobCenter.jobs, null)?.lead : null;
    return lead?.state === "failed" ? lead : null;
  });
  const w = $derived(windowSize.width);
  const lblOff = $derived(holds.lbl.value);
  const repoOff = $derived(holds.repo.value);
  const tucked = $derived(holds.tuck.value);
  const short = $derived(holds.short.value);
  // The bar's height inside its bottom border, so each pill and button is centred on whole device
  // pixels: at a half pixel its icon and its text round apart.
  const inner = () => {
    const s = screenScale.value;
    return (Math.round((short ? 32 : 40) * s) - Math.max(1, Math.floor(s))) / s;
  };
  const inBar = { within: inner };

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

<header class="tb" class:short>
  {#if can.sidebar && onsidebar}
    <button
      class="pill side"
      {@attach capFit(PILL, inBar)}
      class:on={sideOpen}
      aria-label="Sidebar"
      aria-expanded={sideOpen}
      title="Branches, remotes, stashes (Ctrl+Shift+B)"
      onclick={onsidebar}
      transition:foldX><Icon name="sidebar" /></button
    >
  {/if}
  {#if !repoOff}
    <button class="pill repo" {@attach capFit(PILL, inBar)} aria-label="Open repository…" title={root ? `${root} · open another…` : "Open a repository"} onclick={onopenother} transition:foldX>
      <Icon name="repo" />
      <span class="nm">{repoName(root ?? path)}</span>
      <span class="ab"><Icon name="caret" /></span>
    </button>
  {/if}
  {#if root && status && branchesLoaded}
    {#if rebasing}
      <span class="pill br" {@attach capFit(PILL, inBar)} title="Rebasing {rebasing.branch} onto {rebasing.onto}">
        <Icon name="branch" />
        <span class="nm">{middleTruncate(rebasing.branch, 44)}</span>
        <span class="ab">· rebasing</span>
      </span>
    {:else if status.head.kind === "detached"}
      <span class="pill warn" bind:this={branchPill} {@attach capFit(PILL, inBar)} title="Commits made here belong to no branch">
        <Icon name="warning" /> Detached HEAD at {branchName}
        <button class="bare link" disabled={busy} onclick={onnewbranch}>Create branch…</button>
      </span>
    {:else}
      <button
        class="pill br"
        class:on={picking}
        bind:this={branchPill}
        {@attach capFit(PILL, inBar)}
        aria-label="Current branch: {branchName}"
        aria-haspopup="dialog"
        aria-expanded={picking}
        title="Current branch: {branchName}{currentBranch?.upstream ? ` · tracks ${currentBranch.upstream}` : ' · not published'} · switch branch (Ctrl+Shift+K)"
        disabled={!can.switchBranch}
        onclick={onpickbranch}
      >
        <Icon name="branch" />
        <span class="nm">{middleTruncate(branchName, 44)}</span>
        {#if !tucked && currentBranch && (currentBranch.ahead || currentBranch.behind || currentBranch.upstream)}
          <span class="ab" title="Ahead / behind {currentBranch.upstream}" transition:foldX
            ><span class:up={currentBranch.ahead > 0}><Icon name="kUp" />{currentBranch.ahead}</span>
            <span class:down={currentBranch.behind > 0}><Icon name="kDown" />{currentBranch.behind}</span></span
          >
        {/if}
        {#if merging}<span class="ab">· merging</span>{/if}
        <span class="ab"><Icon name="caret" /></span>
      </button>
    {/if}
    {#if !tucked}
      <button {@attach capFit(BUTTON, inBar)} disabled={!can.fetch} title="Fetch all remotes (Ctrl+Shift+F)" onclick={onfetch} transition:foldX
        ><Icon name="kDown" />{#if !lblOff}<span class="lbl" transition:foldX>Fetch</span>{/if}</button
      >
    {/if}
    <button
      {@attach capFit(BUTTON, inBar)}
      class:pri={behind > 0}
      disabled={!can.pull}
      title={currentBranch?.upstream ? `Pull from ${currentBranch.upstream} (Ctrl+Shift+L)` : "No upstream configured"}
      onclick={onpull}
    >
      <Icon name="pull" /><span class="run"
        >{#if !lblOff}<span class="lbl" transition:foldX>Pull</span>{/if}{#if behind}<span class="ab"><Icon name="kDown" />{behind}</span>{/if}</span
      >
    </button>
    <button
      {@attach capFit(BUTTON, inBar)}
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
        >{#if !lblOff}<span class="lbl" transition:foldX>{publish ? "Publish" : "Push"}</span>{/if}{#if ahead}<span class="ab"
            ><Icon name="kUp" />{ahead}</span
          >{/if}</span
      >
    </button>
    {#if !tucked}
      <button {@attach capFit(BUTTON, inBar)} disabled={!can.stash} title="Stash uncommitted changes" onclick={onstash} transition:foldX
        ><Icon name="stash" />{#if !lblOff}<span class="lbl" transition:foldX>Stash…</span>{/if}</button
      >
    {/if}
    <span class="sp"></span>
    {#if failed}
      <button class="failed" {@attach capFit(BUTTON, inBar)} title="{jobLine(failed)} · show its log" onclick={() => jobCenter.show(failed.id)} transition:foldX
        ><Icon name="warning" />{failed.title.split(" ")[0]}</button
      >
    {/if}
    {#if tucked}
      <button class="pill more" {@attach capFit(PILL, inBar)} aria-label="More actions" title="Open another repository, fetch, stash" onclick={openMore} transition:foldX><Icon name="more" /></button>
    {/if}
    <button class="pill undo" {@attach capFit(PILL, inBar)} disabled={!can.undo} title="Undo the last action (Ctrl+Z)" onclick={onundo}>
      <Icon name="undo" />{#if !lblOff}<span class="run" transition:foldX
          ><span class="lbl">Undo{lastAction ? `: ${lastAction}` : ""}</span> <span class="k" aria-hidden="true">Ctrl+Z</span></span
        >{/if}
    </button>
    <button class="pill" {@attach capFit(PILL, inBar)} disabled={!can.redo} title={nextRedo ? `Redo: ${nextRedo} (Ctrl+Y)` : "Redo (Ctrl+Y)"} aria-label="Redo" onclick={onredo}><Icon name="redo" /></button>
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
    /* R14 / R15: labels give way to icons (counts stay), repo picker goes, then Fetch/Stash fold into ⋯. */
    transition: height var(--fold);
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
    flex-shrink: 4;
    font-weight: 600;
    max-width: 220px;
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
  .failed {
    color: var(--bad-ink);
  }
  .side.on {
    background: var(--sel);
  }
  .tb.short {
    height: 32px;
  }
</style>
