<script lang="ts">
  import { onDestroy, untrack } from "svelte";
  import { SvelteSet } from "svelte/reactivity";
  import { ArmedConfirm } from "$lib/armedConfirm.svelte";
  import { capFit, capFitRows } from "$lib/capFit";
  import { getRepoActions, type RepoActions } from "$lib/repo/actions.svelte";
  import { branchFolderMenu, lockMenu, proposalMenu, remoteMenu, stackLevelMenu, stackMenu, unreadableMenu, worktreeMenu } from "$lib/repo/rowMenus";
  import { toggleSet } from "$lib/sets";
  import { plural } from "$lib/text";
  import {
    branches as loadBranches,
    stashes as loadStashes,
    type Branch,
    type BranchStack,
    type Branches,
    type LfsInfo,
    type LfsLock,
    type ProposalSummary,
    type UnreadableProposal,
    type StashEntry,
    type TagInfo,
    type WorktreeInfo,
  } from "$lib/api";
  import { aheadBehind, branchTree, remoteTreeRows, visibleRows } from "$lib/sidebar/tree";
  import { blocks, DrawnBlocks } from "$lib/drawnBlocks.svelte";
  import { branchMenu, remoteBranchMenu, stashMenu, tagMenu, type RefMenuContext } from "$lib/refs/menus";
  import ContextMenu, { menuPosition, type MenuContent, type OpenMenu } from "./ContextMenu.svelte";
  import Icon from "./Icon.svelte";
  import GlyphText from "./GlyphText.svelte";
  import LockIcon from "./LockIcon.svelte";

  const actions = getRepoActions();
  // The small framed actions' height (CSS px), fitted to their labels at every screen scale.
  const SACT = 18;

  let {
    repoId,
    revision,
    active = true,
    busy = false,
    refreshingLocks = false,
    workingOpen = false,
    changesCount = 0,
    oplogOpen = false,
    stopped = null,
    selectedStash = null,
    lfsInfo = null,
    locks = [],
    data = $bindable(null),
    stashList = $bindable([]),
    oncheckout = actions?.guardedCheckout ?? (() => {}),
    onmerge = actions?.openMerge ?? (() => {}),
    onrebase = actions?.openRebase ?? (() => {}),
    oncompare = actions?.compareBranch,
    oncomparetag = actions?.compareTag,
    onworking = actions?.openWorkingFromDrawer,
    onoplog = actions?.toggleOpLogFromDrawer ?? (() => {}),
    oncreatebranch = actions?.openBranchCreate,
    onrenamebranch = actions?.openBranchRename,
    ondeletebranch = actions?.deleteBranch,
    onsetupstream = actions?.setBranchUpstream,
    oncheckoutremote = actions?.openCheckoutRemote,
    onopenpr = actions?.openPrForBranch,
    onstashselect = actions?.selectStashFromDrawer,
    onstashapply = actions?.stashApply,
    onstashpop = actions?.stashPop,
    onstashdrop = actions?.stashDrop,
    onrefreshlocks = actions ? () => actions.refreshLocks() : undefined,
    onunlock = actions?.unlockFile,
    tags = [],
    oncreatetag = actions?.openTagCreate,
    onpushtag = actions?.pushTag,
    ondeletetag = actions?.deleteTag,
    ondeleteremotetag = actions?.deleteRemoteTag,
    onselecttag = actions?.selectTagFromDrawer,
    proposals = [],
    unreadable = [],
    selectedProposal = null,
    onselectproposal = actions?.selectProposalFromDrawer,
    onrejectproposals = actions?.rejectProposals,
    onremoveunreadable = actions?.removeUnreadableProposal,
    stacks = [],
    onrestack = actions?.runRestack,
    onopenstackpr = actions?.openStackPr,
    worktrees = [],
    onproposeworktree = actions?.proposeWorktree,
  }: {
    /** "Rebase current onto" from a branch's context menu. */
    onrebase?: (branch: string) => void;
    /** The loaded branches, bindable so the toolbar can show the current one's ahead / behind. */
    data?: Branches | null;
    stashList?: StashEntry[];
    repoId: number;
    /** Changes after every write or outside change, so the lists reload. */
    revision: number;
    active?: boolean;
    busy?: boolean;
    refreshingLocks?: boolean;
    workingOpen?: boolean;
    changesCount?: number;
    oplogOpen?: boolean;
    /** The merge or rebase in progress, as a menu's reason: no checkout, merge or rebase. */
    stopped?: string | null;
    selectedStash?: number | null;
    lfsInfo?: LfsInfo | null;
    locks?: LfsLock[];
    /** Double-click (or Enter) on a local branch. */
    oncheckout?: (branch: string) => void;
    /** "Merge into current" from a branch's context menu. */
    onmerge?: (branch: string) => void;
    /** "Compare with current": the current branch as A, this one as B (R12). */
    oncompare?: (branch: string) => void;
    /** "Compare with current" on a tag: the tag as A, the current branch as B, so B shows what changed since. */
    oncomparetag?: (tag: string) => void;
    onworking?: () => void;
    onoplog?: () => void;
    oncreatebranch?: (at?: string) => void;
    onrenamebranch?: (branch: string) => void;
    ondeletebranch?: (branch: string, remote?: string) => void;
    onsetupstream?: (branch: string, upstream: string | null) => void;
    oncheckoutremote?: (remoteBranch: string) => void;
    onopenpr?: (branch: string) => void;
    onstashselect?: (index: number) => void;
    onstashapply?: (index: number) => void;
    onstashpop?: (index: number) => void;
    onstashdrop?: (index: number) => void;
    onrefreshlocks?: () => void;
    onunlock?: (path: string, force: boolean) => void;
    tags?: TagInfo[];
    oncreatetag?: () => void;
    onpushtag?: (remote: string, name: string) => void;
    ondeletetag?: (name: string) => void;
    ondeleteremotetag?: (remote: string, name: string) => void;
    onselecttag?: (target: string) => void;
    proposals?: ProposalSummary[];
    unreadable?: UnreadableProposal[];
    selectedProposal?: string | null;
    onselectproposal?: (id: string) => void;
    onrejectproposals?: (ids: string[]) => void;
    onremoveunreadable?: (id: string) => void;
    stacks?: BranchStack[];
    onrestack?: (topBranch: string, onto: string) => void;
    onopenstackpr?: (url: string) => void;
    worktrees?: WorktreeInfo[];
    onproposeworktree?: (wt: WorktreeInfo) => void;
  } = $props();

  let error = $state<string | null>(null);
  let stashError = $state<string | null>(null);
  /** Bumped by Retry, to read the lists again. */
  let retries = $state(0);
  const collapsed = new SvelteSet<string>();
  const openRemotes = new SvelteSet<string>();
  const flippedFolders = new SvelteSet<string>();
  /** The remotes and their open branch lists as rows, drawn as they near the view: an open remote can hold thousands. */
  const remoteBlocks = $derived(blocks(remoteTreeRows(data?.remotes ?? [], openRemotes, flippedFolders), 200));
  const remotesShown = new DrawnBlocks();
  let sideEl = $state<HTMLElement | null>(null);
  $effect(() => {
    void repoId;
    void openRemotes.size;
    untrack(() => remotesShown.reset());
  });
  $effect(() => {
    if (sideEl) {
      return remotesShown.watch(sideEl);
    }
  });

  let menu = $state<OpenMenu | null>(null);
  const current = $derived(data?.local.find((b) => b.current)?.name ?? null);

  const merging = $derived(!!stopped);
  const waiting = $derived(busy ? "another action is running" : null);

  const refs = (): RefMenuContext => ({
    current,
    remotes: data?.remotes ?? [],
    waiting,
    blocked: waiting ?? stopped,
    oncheckout,
    oncheckoutremote,
    onmerge,
    onrebase,
    oncompare,
    oncomparetag,
    oncreatebranch,
    onrenamebranch,
    ondeletebranch,
    onsetupstream,
    onopenpr,
    onstashapply,
    onstashpop,
    onstashdrop,
    onselecttag,
    onpushtag,
    ondeletetag,
    ondeleteremotetag,
  });

  function openMenu(event: MouseEvent, content: MenuContent | null) {
    event.preventDefault();
    if (content?.items.length) {
      menu = { ...menuPosition(event), ...content };
    }
  }

  async function openRemoteMenu(event: MouseEvent, acts: RepoActions, remote: string) {
    event.preventDefault();
    const at = menuPosition(event);
    try {
      menu = { ...at, ...(await remoteMenu(acts, repoId, remote)) };
    } catch (err) {
      acts.reportError(String(err));
    }
  }

  function onBranchKey(event: KeyboardEvent, branch: Branch) {
    if (event.key === "Enter" && !branch.current && !merging && !busy) {
      oncheckout(branch.name);
    } else if (event.key === "F2" && !busy && !merging && onrenamebranch) {
      event.preventDefault();
      onrenamebranch(branch.name);
    } else if (event.key === "Delete" && !busy && !merging && !branch.current && ondeletebranch) {
      event.preventDefault();
      ondeletebranch(branch.name);
    }
  }

  const rows = $derived(data ? visibleRows(branchTree(data.local), collapsed) : []);

  $effect(() => {
    let stale = false;
    const id = repoId;
    const rev = revision;
    void retries;
    if (!active && rev === 0) {
      return;
    }
    loadBranches(id).then(
      (b) => {
        if (!stale && repoId === id && revision === rev) {
          data = b;
          error = null;
        }
      },
      (err) => {
        if (!stale) {
          error = String(err);
        }
      },
    );
    loadStashes(id).then(
      (s) => {
        if (!stale && repoId === id && revision === rev) {
          stashList = s;
          stashError = null;
        }
      },
      (err) => {
        if (!stale) {
          stashError = String(err);
        }
      },
    );
    return () => {
      stale = true;
    };
  });

  const picked = new SvelteSet<string>();
  let pickAnchor: string | null = null;
  $effect(() => {
    const valid = new Set(proposals.map((p) => p.id));
    untrack(() => {
      for (const id of picked) {
        if (!valid.has(id)) {
          picked.delete(id);
        }
      }
      if (pickAnchor && !valid.has(pickAnchor)) {
        pickAnchor = null;
      }
    });
  });
  const pickedIds = $derived(proposals.filter((p) => picked.has(p.id)).map((p) => p.id));
  /** Which reject or remove button waits for its second click; an unreadable proposal's by its id. */
  const armed = new ArmedConfirm<string>();
  onDestroy(() => armed.clear());

  function pickProposal(event: MouseEvent, id: string) {
    armed.clear();
    const ctrl = event.ctrlKey || event.metaKey;
    if (!ctrl && !event.shiftKey) {
      picked.clear();
      pickAnchor = id;
      onselectproposal?.(id);
      return;
    }
    if (picked.size === 0 && selectedProposal) {
      picked.add(selectedProposal);
    }
    const anchor = pickAnchor ?? selectedProposal;
    const from = proposals.findIndex((p) => p.id === anchor);
    const to = proposals.findIndex((p) => p.id === id);
    if (event.shiftKey && from >= 0 && to >= 0) {
      if (!ctrl) {
        picked.clear();
      }
      for (const p of proposals.slice(Math.min(from, to), Math.max(from, to) + 1)) {
        picked.add(p.id);
      }
      return;
    }
    toggleSet(picked, id);
    pickAnchor = id;
  }

  function rejectClick(kind: "picked" | "all") {
    if (!armed.confirm(kind)) {
      return;
    }
    const ids = kind === "all" ? proposals.map((p) => p.id) : pickedIds;
    picked.clear();
    onrejectproposals?.(ids);
  }

  function onProposalKey(event: KeyboardEvent, id: string) {
    if (event.key === "Delete" && !busy && onrejectproposals) {
      event.preventDefault();
      if (pickedIds.length === 0) {
        picked.add(id);
      }
      rejectClick("picked");
    }
  }
</script>

<nav class="side" aria-label="Sidebar" bind:this={sideEl} {@attach capFitRows({ css: "--row-h-sm", or: 22 })}>
  {#if error}
    <p role="alert">{error}</p>
  {/if}

  <section aria-label="History">
    <h3>Workspace</h3>
    <ul>
      {#if onworking}
        <li>
          <button class="it" class:sel={workingOpen} aria-label="Working copy" aria-pressed={workingOpen} onclick={onworking}>
            <span class="ic"><Icon name="edit" /></span>Working copy{#if changesCount > 0}<span class="wcount">{changesCount}</span>{/if}<span class="r">Ctrl+1</span>
          </button>
        </li>
      {/if}
      <li>
        <button class="it" class:sel={oplogOpen} aria-label="Op log" aria-pressed={oplogOpen} onclick={onoplog}>
          <span class="ic"><Icon name="undo" /></span>Op log<span class="r">Ctrl+3</span>
        </button>
      </li>
    </ul>
  </section>

  {#if proposals.length + unreadable.length > 0}
    <section aria-label="Inbox">
      <h3>
        Inbox <span class="ct">{proposals.length + unreadable.length}</span>
        {#if onrejectproposals && proposals.length > 0}
          {#if pickedIds.length > 0}
            <button
              type="button"
              class="sact hact"
              {@attach capFit(SACT)}
              class:armed={armed.isArmed("picked")}
              disabled={busy}
              title="Reject the selected proposals"
              onclick={() => rejectClick("picked")}>{armed.isArmed("picked") ? `Reject ${pickedIds.length}?` : `Reject ${pickedIds.length}`}</button
            >
          {:else}
            <button
              type="button"
              class="sact hact"
              {@attach capFit(SACT)}
              class:armed={armed.isArmed("all")}
              disabled={busy}
              title={armed.isArmed("all") ? "Click again to reject every proposal in the Inbox" : "Reject every proposal in the Inbox"}
              onclick={() => rejectClick("all")}>{armed.isArmed("all") ? `Reject ${proposals.length}?` : "Clear"}</button
            >
          {/if}
        {/if}
      </h3>
      <ul>
        {#each proposals as proposal (proposal.id)}
          {@const subject = proposal.message.split(/\r?\n/, 1)[0] ?? proposal.message}
          {@const sel = picked.size > 0 ? picked.has(proposal.id) : proposal.id === selectedProposal}
          <li>
            <button
              class="it"
              class:sel
              aria-current={proposal.id === selectedProposal ? "true" : undefined}
              aria-pressed={picked.size > 0 ? sel : undefined}
              title="{subject} · {proposal.agent} · Ctrl/Shift-click to select several, Del to reject"
              onmousedown={(e) => {
                if (e.shiftKey) {
                  e.preventDefault();
                }
              }}
              onclick={(e) => pickProposal(e, proposal.id)}
              onkeydown={(e) => onProposalKey(e, proposal.id)}
              oncontextmenu={actions && ((e) => openMenu(e, proposalMenu(actions, proposal, picked.has(proposal.id) ? pickedIds : undefined)))}
            >
              <span class="ic"><Icon name="sparkle" /></span>
              <span class="nm">{subject}</span>
              {#if proposal.riskFlags.length > 0}
                <span class="r warn-ct"><Icon name="warning" />{proposal.riskFlags.length}</span>
              {:else}
                <span class="r">{proposal.agent}</span>
              {/if}
            </button>
          </li>
        {/each}
        {#each unreadable as u (u.id)}
          <li oncontextmenu={actions && ((e) => openMenu(e, unreadableMenu(actions, u)))}>
            <div class="it" title="Damaged, or written by a newer gitgud: {u.reason}">
              <span class="ic warn-ct"><Icon name="warning" /></span>
              <span class="nm">Unreadable proposal</span>
              {#if onremoveunreadable}
                <button
                  type="button"
                  class="sact"
                  {@attach capFit(SACT)}
                  class:armed={armed.isArmed(u.id)}
                  disabled={busy}
                  title={armed.isArmed(u.id) ? "Click again to delete it for good" : "Delete this proposal"}
                  onclick={() => armed.confirm(u.id) && onremoveunreadable(u.id)}>{armed.isArmed(u.id) ? "Remove?" : "Remove"}</button
                >
              {/if}
            </div>
          </li>
        {/each}
      </ul>
    </section>
  {/if}

  {#if worktrees.length > 0}
    <section aria-label="Agent Worktrees">
      <h3>Agent Worktrees <span class="ct">{worktrees.length}</span></h3>
      <ul>
        {#each worktrees as wt (wt.path)}
          {@const label = wt.branch ?? wt.path.split(/[\\/]/).pop() ?? wt.path}
          <li oncontextmenu={actions && ((e) => openMenu(e, worktreeMenu(actions, wt)))}>
            <div class="it" title={wt.path}>
              <span class="ic"><Icon name="worktree" /></span>
              <span class="nm">{label}</span>
              {#if wt.dirtyCount > 0}
                <span class="r">{wt.dirtyCount}</span>
                {#if onproposeworktree}
                  <button
                    type="button"
                    class="sact"
                    {@attach capFit(SACT)}
                    disabled={busy || merging}
                    title="Import dirty changes as a gitgud proposal"
                    onclick={() => onproposeworktree(wt)}>Propose</button
                  >
                {/if}
              {/if}
            </div>
          </li>
        {/each}
      </ul>
    </section>
  {/if}

  <section aria-label="Branches">
    <h3>
      Branches <span class="ct">{data?.local.length ?? ""}</span>
      {#if oncreatebranch}
        <button class="add ghost icon xxs" title="New branch (Ctrl+B)" aria-label="New branch" disabled={busy || merging} onclick={() => oncreatebranch()}
          ><Icon name="add" /></button
        >
      {/if}
    </h3>
    <ul>
      {#each rows as { node, depth } (node.kind === "folder" ? node.path : node.branch.name)}
        <li style:--depth={depth}>
          {#if node.kind === "folder"}
            <button
              class="it"
              title={node.path}
              aria-expanded={!collapsed.has(node.path)}
              onclick={() => toggleSet(collapsed, node.path)}
              oncontextmenu={actions &&
                ((e) => openMenu(e, branchFolderMenu(actions, node.path, !collapsed.has(node.path), () => toggleSet(collapsed, node.path))))}
            >
              <span class="ic"><Icon name={collapsed.has(node.path) ? "folder" : "folderOpen"} /></span><span class="nm">{node.name}/</span>
            </button>
          {:else}
            {@const branch = node.branch}
            <button
              class="it"
              class:cur={branch.current}
              aria-current={branch.current ? "true" : undefined}
              title={branch.current ? `${branch.name} · current branch · right-click for more` : `Double-click to check out ${branch.name} · right-click for more`}
              aria-disabled={busy && !branch.current ? "true" : undefined}
              ondblclick={() => !branch.current && !merging && !busy && oncheckout(branch.name)}
              onkeydown={(e) => onBranchKey(e, branch)}
              oncontextmenu={(e) => openMenu(e, branchMenu(refs(), branch))}
            >
              <span class="ic">{#if branch.current}<Icon name="check" />{/if}</span><span class="nm">{node.name}</span><span class="r"
                ><GlyphText text={aheadBehind(branch)} /></span
              >
            </button>
          {/if}
        </li>
      {/each}
    </ul>
  </section>

  {#if stacks.length > 0}
    <section aria-label="Stacks">
      <h3>Stacks <span class="ct">{stacks.length}</span></h3>
      {#each stacks as stack (stack.levels.map((l) => l.branch).join(">"))}
        {@const top = stack.levels[stack.levels.length - 1]}
        {@const stale = stack.levels.some((l) => l.needsRestack)}
        <div class="stack-grp">
          <!-- svelte-ignore a11y_no_static_element_interactions -->
          <div class="stack-head" oncontextmenu={actions && ((e) => openMenu(e, stackMenu(actions, stack.root, stack.levels)))}>
            <span class="nm">on {stack.root}</span>
            {#if stale && onrestack && top}
              <button
                type="button"
                class="sact"
                {@attach capFit(SACT)}
                disabled={busy || merging}
                title="Rebase this entire stack onto {stack.root}"
                onclick={() => onrestack(top.branch, stack.root)}>Restack</button
              >
            {/if}
          </div>
          <ul>
            {#each stack.levels as lvl (lvl.branch)}
              <li oncontextmenu={actions && ((e) => openMenu(e, stackLevelMenu(actions, lvl)))}>
                <div class="it" class:cur={lvl.current} title="{lvl.branch} → {lvl.base}">
                  <span class="ic"><Icon name={lvl.needsRestack ? "refresh" : lvl.current ? "check" : "stackChild"} /></span>
                  <span class="nm">{lvl.branch}</span>
                  <span class="r">{plural(lvl.commits, "commit")}</span>
                  {#if lvl.prUrl && onopenstackpr}
                    <button
                      type="button"
                      class="sact"
                      {@attach capFit(SACT)}
                      aria-label="Open PR for {lvl.branch}"
                      title="Open PR: {lvl.branch} → {lvl.base}"
                      onclick={() => lvl.prUrl && onopenstackpr(lvl.prUrl)}>PR <Icon name="external" /></button
                    >
                  {/if}
                </div>
              </li>
            {/each}
          </ul>
        </div>
      {/each}
    </section>
  {/if}

  <section aria-label="Remotes">
    <h3>Remotes</h3>
    <ul>
      {#each remoteBlocks as block, b (b)}
        {#if !remotesShown.drawn.has(b)}
          <li class="spacer" aria-hidden="true" style:height="calc({block.length} * var(--row-h-sm, 22px))" use:remotesShown.spacer={b}></li>
        {:else}
          {#each block as row (row.key)}
            {#if row.kind === "remote"}
              <li>
                <button
                  class="it"
                  aria-expanded={row.open}
                  onclick={() => toggleSet(openRemotes, row.remote)}
                  oncontextmenu={actions && ((e) => openRemoteMenu(e, actions, row.remote))}
                >
                  <span class="ic"><Icon name={row.open ? "chevronDown" : "chevronRight"} /></span><span class="nm">{row.remote}</span><span class="r">{row.count}</span>
                </button>
              </li>
            {:else if row.kind === "folder"}
              {@const toggle = () => toggleSet(flippedFolders, row.key)}
              <li style:--depth={row.depth}>
                <button
                  class="it"
                  title="{row.remote}/{row.path}"
                  aria-expanded={row.open}
                  onclick={toggle}
                  oncontextmenu={actions && ((e) => openMenu(e, branchFolderMenu(actions, row.path, row.open, toggle)))}
                >
                  <span class="ic"><Icon name={row.open ? "folderOpen" : "folder"} /></span><span class="nm">{row.name}/</span><span class="r">{row.count}</span>
                </button>
              </li>
            {:else}
              <li style:--depth={row.depth}>
                <button class="it leaf" title="{row.name} · right-click for actions" oncontextmenu={(e) => openMenu(e, remoteBranchMenu(refs(), row.name, row.remote))}>
                  <span class="ic"></span><span class="nm">{row.label}</span>
                </button>
              </li>
            {/if}
          {/each}
        {/if}
      {/each}
    </ul>
  </section>

  {#if tags.length > 0 || oncreatetag}
    <section aria-label="Tags">
      <h3>
        Tags <span class="ct">{tags.length || ""}</span>
        {#if oncreatetag}
          <button
            type="button"
            class="add ghost icon xxs"
            title="New tag"
            aria-label="New tag"
            disabled={busy || merging}
            onclick={() => oncreatetag()}><Icon name="add" /></button
          >
        {/if}
      </h3>
      {#if tags.length > 0}
        <ul>
          {#each tags as tag (tag.name)}
            <li>
              <button
                type="button"
                class="it"
                title={tag.message ? `${tag.name} (${tag.shortTarget}) — ${tag.message}` : `${tag.name} (${tag.shortTarget})`}
                onclick={() => onselecttag?.(tag.target)}
                oncontextmenu={(e) => openMenu(e, tagMenu(refs(), tag))}
              >
                <span class="ic"><Icon name={tag.annotated ? "tag" : "tagOutline"} /></span><span class="nm">{tag.name}</span>
                <span class="r">{tag.shortTarget}</span>
              </button>
            </li>
          {/each}
        </ul>
      {/if}
    </section>
  {/if}

  {#if stashList.length > 0 || stashError}
    <section aria-label="Stashes">
      <h3>Stashes <span class="ct">{stashList.length || ""}</span></h3>
      {#if stashError}
        <p class="err" role="alert">
          Can't read the stashes: {stashError}
          <button type="button" class="link" onclick={() => (retries += 1)}>Retry</button>
        </p>
      {/if}
      <ul>
        {#each stashList as s (s.id)}
          <li>
            <button
              class="it"
              class:sel={selectedStash === s.index}
              title="stash@{`{${s.index}}`}: {s.message}"
              onclick={() => onstashselect?.(s.index)}
              oncontextmenu={(e) => openMenu(e, stashMenu(refs(), s))}
            >
              <span class="ic"><Icon name="stash" /></span><span class="nm">{s.message}</span>
            </button>
          </li>
        {/each}
      </ul>
    </section>
  {/if}

  {#if lfsInfo?.supportsLocks && (locks.length > 0 || lfsInfo.tracked)}
    <section aria-label="Locks">
      <h3>
        Locks
        <span class="ct">{locks.length}</span>
        {#if onrefreshlocks}
          <button type="button" class="add ghost icon xxs" disabled={busy || refreshingLocks} aria-label="Refresh locks" title="Refresh LFS locks" onclick={onrefreshlocks}
            ><Icon name="refresh" /></button
          >
        {/if}
      </h3>
      {#if locks.length === 0}
        <div class="it leaf">No files locked</div>
      {:else}
        <ul>
          {#each locks as lock (lock.id + lock.path)}
            {@const base = lock.path.split("/").pop() ?? lock.path}
            <li oncontextmenu={actions && ((e) => openMenu(e, lockMenu(actions, lock)))}>
              <div class="it" title="{lock.path} · {lock.owner}">
                <span class="ic"><LockIcon size={10} /></span>
                <span class="nm">{base}</span>
                <span class="r">{lock.ours ? "you" : lock.owner}</span>
                {#if onunlock}
                  <button
                    type="button"
                    class="add ghost icon xxs"
                    disabled={busy}
                    aria-label="{lock.ours ? 'Unlock' : 'Force unlock'} {lock.path}"
                    title={lock.ours ? `Unlock ${lock.path}` : `Force unlock… · held by ${lock.owner}`}
                    onclick={() => onunlock(lock.path, !lock.ours)}><Icon name="close" /></button
                  >
                {/if}
              </div>
            </li>
          {/each}
        </ul>
      {/if}
    </section>
  {/if}
</nav>

{#if menu}
  <ContextMenu {...menu} onclose={() => (menu = null)} />
{/if}

<style>
  .side {
    overflow-y: auto;
    background: var(--panel);
    border-right: 1px solid var(--line);
    padding-bottom: 8px;
  }
  section {
    padding: 6px 0 2px;
  }
  h3 {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 0;
    padding: 3px 10px;
    font: 600 10.5px var(--mono);
    text-transform: uppercase;
    letter-spacing: 0.05em;
    color: var(--muted);
  }
  .err {
    margin: 2px 10px 4px;
    color: var(--bad-ink);
    overflow-wrap: anywhere;
  }
  .ct {
    margin-left: auto;
    font-weight: 400;
  }
  /* Overlaps the header's padding so the 18 px button doesn't make the header row taller. */
  .add {
    margin: -2px 0;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .it {
    border: 0;
    background: transparent;
    font: inherit;
    color: inherit;
    text-align: left;
    box-sizing: border-box;
    display: flex;
    align-items: center;
    gap: 6px;
    width: 100%;
    height: var(--fit-h, var(--row-h-sm, 22px));
    padding: var(--fit-pt, 0px) 10px var(--fit-pb, 0px) calc(10px + var(--depth, 0) * 14px);
    white-space: nowrap;
    overflow: hidden;
    cursor: default;
  }
  .nm {
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .it:hover {
    background: var(--hover);
  }
  .it[aria-disabled] {
    color: var(--muted);
  }
  .it.cur {
    font-weight: 600;
  }
  .it.sel {
    background: var(--sel);
  }
  .ic {
    width: 12px;
    text-align: center;
    color: var(--muted);
    flex: none;
  }
  .r {
    flex: none;
    margin-left: auto;
    color: var(--muted);
    font: 10.5px var(--mono);
  }
  .warn-ct {
    color: var(--warn-ink);
  }
  .wcount {
    font: 600 10px var(--mono);
    color: var(--l0);
  }
  .stack-grp {
    margin-bottom: 4px;
  }
  .stack-head {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 2px 10px;
    font: 600 10.5px var(--mono);
    color: var(--muted);
  }
  .sact {
    background: transparent;
    height: auto;
    margin-left: auto;
    padding: 0 5px;
    border: 1px solid var(--line);
    border-radius: 3px;
    font: 600 10px/16px var(--mono);
    color: var(--l0);
    cursor: default;
  }
  .sact:hover:not(:disabled) {
    background: var(--hover);
  }
  .sact:disabled {
    opacity: 0.5;
  }
  .hact {
    flex: none;
    white-space: nowrap;
    margin-left: 0;
    text-transform: none;
    letter-spacing: 0;
  }
  .sact.armed {
    border-color: var(--warn-ink);
    color: var(--warn-ink);
  }
  .leaf {
    color: var(--muted);
  }
  .leaf:hover {
    color: var(--fg);
  }
</style>
