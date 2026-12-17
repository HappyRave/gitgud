<script lang="ts">
  import { onDestroy, untrack } from "svelte";
  import { SvelteSet } from "svelte/reactivity";
  import { ArmedConfirm } from "$lib/armedConfirm.svelte";
  import { capFit, capFitRows } from "$lib/capFit";
  import { repoTab } from "$lib/repo/context";
  import { refActions } from "$lib/repo/menus";
  import { branchFolderMenu, lockMenu, proposalMenu, remoteMenu, stackLevelMenu, stackMenu, unreadableMenu, worktreeMenu } from "$lib/repo/rowMenus";
  import { toggleSet } from "$lib/sets";
  import { fileName, plural, repoName } from "$lib/text";
  import {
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

  const { session, nav, actions, menus } = repoTab();
  // The small framed actions' height (CSS px), fitted to their labels at every screen scale.
  const SACT = 18;

  let {
    repoId,
    busy = false,
    refreshingLocks = false,
    workingOpen = false,
    changesCount = 0,
    oplogOpen = false,
    stopped = null,
    selectedStash = null,
    lfsInfo = null,
    locks = [],
    data = null,
    stashList = [],
    error = null,
    stashError = null,
    onretry,
    tags = [],
    proposals = [],
    unreadable = [],
    selectedProposal = null,
    stacks = [],
    worktrees = [],
  }: {
    /** The branches and stashes as the tab last read them (`RepoExtras`). */
    data?: Branches | null;
    stashList?: StashEntry[];
    /** Why the branches / the stashes couldn't be read. */
    error?: string | null;
    stashError?: string | null;
    /** Reads the lists again. */
    onretry?: () => void;
    repoId: number;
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
    tags?: TagInfo[];
    proposals?: ProposalSummary[];
    unreadable?: UnreadableProposal[];
    selectedProposal?: string | null;
    stacks?: BranchStack[];
    worktrees?: WorktreeInfo[];
  } = $props();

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
    ...refActions(nav, actions),
  });

  function openMenu(event: MouseEvent, content: MenuContent | null) {
    event.preventDefault();
    if (content?.items.length) {
      menu = { ...menuPosition(event), ...content };
    }
  }

  async function openRemoteMenu(event: MouseEvent, remote: string) {
    event.preventDefault();
    const at = menuPosition(event);
    try {
      menu = { ...at, ...(await remoteMenu(menus, repoId, remote)) };
    } catch (err) {
      session.reportError(err);
    }
  }

  function onBranchKey(event: KeyboardEvent, branch: Branch) {
    if (event.key === "Enter" && !branch.current && !merging && !busy) {
      actions.guardedCheckout(branch.name);
    } else if (event.key === "F2" && !busy && !merging) {
      event.preventDefault();
      nav.openBranchRename(branch.name);
    } else if (event.key === "Delete" && !busy && !merging && !branch.current) {
      event.preventDefault();
      actions.deleteBranch(branch.name);
    }
  }

  const rows = $derived(data ? visibleRows(branchTree(data.local), collapsed) : []);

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
      nav.selectProposalFromDrawer(id);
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
    actions.rejectProposals(ids);
  }

  function onProposalKey(event: KeyboardEvent, id: string) {
    if (event.key === "Delete" && !busy) {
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
      <li>
        <button class="it" class:sel={workingOpen} aria-label="Working copy" aria-pressed={workingOpen} onclick={nav.openWorkingFromDrawer}>
          <span class="ic"><Icon name="edit" /></span>Working copy{#if changesCount > 0}<span class="wcount">{changesCount}</span>{/if}<span class="r">Ctrl+1</span>
        </button>
      </li>
      <li>
        <button class="it" class:sel={oplogOpen} aria-label="Op log" aria-pressed={oplogOpen} onclick={nav.toggleOpLogFromDrawer}>
          <span class="ic"><Icon name="undo" /></span>Op log<span class="r">Ctrl+3</span>
        </button>
      </li>
    </ul>
  </section>

  {#if proposals.length + unreadable.length > 0}
    <section aria-label="Inbox">
      <h3>
        Inbox <span class="ct">{proposals.length + unreadable.length}</span>
        {#if proposals.length > 0}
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
              oncontextmenu={(e) => openMenu(e, proposalMenu(menus, proposal, picked.has(proposal.id) ? pickedIds : undefined))}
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
          <li oncontextmenu={(e) => openMenu(e, unreadableMenu(menus, u))}>
            <div class="it" title="Damaged, or written by a newer gitgud: {u.reason}">
              <span class="ic warn-ct"><Icon name="warning" /></span>
              <span class="nm">Unreadable proposal</span>
              <button
                type="button"
                class="sact"
                {@attach capFit(SACT)}
                class:armed={armed.isArmed(u.id)}
                disabled={busy}
                title={armed.isArmed(u.id) ? "Click again to delete it for good" : "Delete this proposal"}
                onclick={() => armed.confirm(u.id) && actions.removeUnreadableProposal(u.id)}>{armed.isArmed(u.id) ? "Remove?" : "Remove"}</button
              >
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
          {@const label = wt.branch ?? repoName(wt.path)}
          <li oncontextmenu={(e) => openMenu(e, worktreeMenu(menus, wt))}>
            <div class="it" title={wt.path}>
              <span class="ic"><Icon name="worktree" /></span>
              <span class="nm">{label}</span>
              {#if wt.dirtyCount > 0}
                <span class="r">{wt.dirtyCount}</span>
                <button
                  type="button"
                  class="sact"
                  {@attach capFit(SACT)}
                  disabled={busy || merging}
                  title="Import dirty changes as a gitgud proposal"
                  onclick={() => actions.proposeWorktree(wt)}>Propose</button
                >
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
      <button class="add ghost icon xxs" title="New branch (Ctrl+B)" aria-label="New branch" disabled={busy || merging} onclick={() => nav.openBranchCreate()}
        ><Icon name="add" /></button
      >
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
              oncontextmenu={(e) => openMenu(e, branchFolderMenu(menus, node.path, !collapsed.has(node.path), () => toggleSet(collapsed, node.path)))}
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
              ondblclick={() => !branch.current && !merging && !busy && actions.guardedCheckout(branch.name)}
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
          <div class="stack-head" oncontextmenu={(e) => openMenu(e, stackMenu(menus, stack.root, stack.levels))}>
            <span class="nm">on {stack.root}</span>
            {#if stale && top}
              <button
                type="button"
                class="sact"
                {@attach capFit(SACT)}
                disabled={busy || merging}
                title="Rebase this entire stack onto {stack.root}"
                onclick={() => actions.runRestack(top.branch, stack.root)}>Restack</button
              >
            {/if}
          </div>
          <ul>
            {#each stack.levels as lvl (lvl.branch)}
              <li oncontextmenu={(e) => openMenu(e, stackLevelMenu(menus, lvl))}>
                <div class="it" class:cur={lvl.current} title="{lvl.branch} → {lvl.base}">
                  <span class="ic"><Icon name={lvl.needsRestack ? "refresh" : lvl.current ? "check" : "stackChild"} /></span>
                  <span class="nm">{lvl.branch}</span>
                  <span class="r">{plural(lvl.commits, "commit")}</span>
                  {#if lvl.prUrl}
                    <button
                      type="button"
                      class="sact"
                      {@attach capFit(SACT)}
                      aria-label="Open PR for {lvl.branch}"
                      title="Open PR: {lvl.branch} → {lvl.base}"
                      onclick={() => lvl.prUrl && actions.openStackPr(lvl.prUrl)}>PR <Icon name="external" /></button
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
                  oncontextmenu={(e) => openRemoteMenu(e, row.remote)}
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
                  oncontextmenu={(e) => openMenu(e, branchFolderMenu(menus, row.path, row.open, toggle))}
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

  <section aria-label="Tags">
    <h3>
      Tags <span class="ct">{tags.length || ""}</span>
      <button
        type="button"
        class="add ghost icon xxs"
        title="New tag"
        aria-label="New tag"
        disabled={busy || merging}
        onclick={() => nav.openTagCreate()}><Icon name="add" /></button
      >
    </h3>
    {#if tags.length > 0}
      <ul>
        {#each tags as tag (tag.name)}
          <li>
            <button
              type="button"
              class="it"
              title={tag.message ? `${tag.name} (${tag.shortTarget}) — ${tag.message}` : `${tag.name} (${tag.shortTarget})`}
              onclick={() => nav.selectTagFromDrawer(tag.target)}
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

  {#if stashList.length > 0 || stashError}
    <section aria-label="Stashes">
      <h3>Stashes <span class="ct">{stashList.length || ""}</span></h3>
      {#if stashError}
        <p class="err" role="alert">
          Can't read the stashes: {stashError}
          <button type="button" class="link" onclick={() => onretry?.()}>Retry</button>
        </p>
      {/if}
      <ul>
        {#each stashList as s (s.id)}
          <li>
            <button
              class="it"
              class:sel={selectedStash === s.index}
              title="stash@{`{${s.index}}`}: {s.message}"
              onclick={() => nav.selectStashFromDrawer(s.index)}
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
        <button
          type="button"
          class="add ghost icon xxs"
          disabled={busy || refreshingLocks}
          aria-label="Refresh locks"
          title="Refresh LFS locks"
          onclick={() => actions.refreshLocks()}><Icon name="refresh" /></button
        >
      </h3>
      {#if locks.length === 0}
        <div class="it leaf">No files locked</div>
      {:else}
        <ul>
          {#each locks as lock (lock.id + lock.path)}
            <li oncontextmenu={(e) => openMenu(e, lockMenu(menus, lock))}>
              <div class="it" title="{lock.path} · {lock.owner}">
                <span class="ic"><LockIcon size={10} /></span>
                <span class="nm">{fileName(lock.path)}</span>
                <span class="r">{lock.ours ? "you" : lock.owner}</span>
                <button
                  type="button"
                  class="add ghost icon xxs"
                  disabled={busy}
                  aria-label="{lock.ours ? 'Unlock' : 'Force unlock'} {lock.path}"
                  title={lock.ours ? `Unlock ${lock.path}` : `Force unlock… · held by ${lock.owner}`}
                  onclick={() => actions.unlockFile(lock.path, !lock.ours)}><Icon name="close" /></button
                >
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
