<script lang="ts">
  import { untrack } from "svelte";
  import { SvelteSet } from "svelte/reactivity";
  import { repoTab } from "$lib/repo/context";
  import { branchFolderMenu, lockMenu, remoteMenu, stackLevelMenu, stackMenu, worktreeMenu } from "$lib/repo/rowMenus";
  import { toggleSet } from "$lib/util";
  import { fileName, plural, repoName } from "$lib/text";
  import type { Branch } from "$lib/api";
  import { aheadBehind, branchTree, remoteTreeRows, visibleRows } from "$lib/sidebar/tree";
  import { blocks, DrawnBlocks } from "$lib/drawnBlocks.svelte";
  import { branchMenu, remoteBranchMenu, stashMenu, tagMenu } from "$lib/refs/menus";
  import { menuPosition, type MenuContent, type OpenMenu } from "$lib/menu";
  import ContextMenu from "$lib/components/chrome/ContextMenu.svelte";
  import Icon from "$lib/components/chrome/Icon.svelte";
  import GlyphText from "$lib/components/chrome/GlyphText.svelte";
  import LockIcon from "$lib/components/chrome/LockIcon.svelte";
  import InboxSection from "./InboxSection.svelte";

  const { session, nav, actions, menus, extras, edits, conflicts } = repoTab();

  const repoId = $derived(session.id ?? 0);
  const busy = $derived(session.busy);
  const refreshingLocks = $derived(extras.refreshingLocks);
  const workingOpen = $derived(nav.inspector === "working" && !nav.detail && !edits.planning && !edits.done);
  const changesCount = $derived(session.status?.entries.length ?? 0);
  const oplogOpen = $derived(nav.inspector === "oplog" && !nav.detail);
  const stopped = $derived(conflicts.view ? session.stopped : null);
  const selectedStash = $derived(nav.detail?.kind === "stash" ? nav.detail.id : null);
  const lfsInfo = $derived(extras.lfs);
  const locks = $derived(extras.locks);
  const data = $derived(extras.branchData);
  const stashList = $derived(extras.stashList);
  const error = $derived(extras.branchError);
  const stashError = $derived(extras.stashError);
  const tags = $derived(extras.tagList);
  const stacks = $derived(extras.stackList);
  const worktrees = $derived(extras.linkedWorktrees);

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
  const tagBlocks = $derived(blocks(tags, 200));
  const tagsShown = new DrawnBlocks();
  $effect(() => {
    void repoId;
    untrack(() => tagsShown.reset());
  });
  $effect(() => {
    if (sideEl) {
      const stops = [remotesShown.watch(sideEl), tagsShown.watch(sideEl)];
      return () => stops.forEach((stop) => stop());
    }
  });

  let menu = $state<OpenMenu | null>(null);
  const merging = $derived(!!stopped);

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

</script>

<nav class="side" aria-label="Sidebar" bind:this={sideEl}>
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

  <InboxSection onmenu={openMenu} />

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
              oncontextmenu={(e) => openMenu(e, branchMenu(menus.refs(), branch))}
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
                <button class="it leaf" title="{row.name} · right-click for actions" oncontextmenu={(e) => openMenu(e, remoteBranchMenu(menus.refs(), row.name, row.remote))}>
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
        {#each tagBlocks as block, b (b)}
          {#if !tagsShown.drawn.has(b)}
            <li class="spacer" aria-hidden="true" style:height="calc({block.length} * var(--row-h-sm, 22px))" use:tagsShown.spacer={b}></li>
          {:else}
            {#each block as tag (tag.name)}
              <li>
                <button
                  type="button"
                  class="it"
                  title={tag.message ? `${tag.name} (${tag.shortTarget}) — ${tag.message}` : `${tag.name} (${tag.shortTarget})`}
                  onclick={() => nav.selectTagFromDrawer(tag.target)}
                  oncontextmenu={(e) => openMenu(e, tagMenu(menus.refs(), tag))}
                >
                  <span class="ic"><Icon name={tag.annotated ? "tag" : "tagOutline"} /></span><span class="nm">{tag.name}</span>
                  <span class="r">{tag.shortTarget}</span>
                </button>
              </li>
            {/each}
          {/if}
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
          <button type="button" class="link" onclick={() => extras.refsRetries++}>Retry</button>
        </p>
      {/if}
      <ul>
        {#each stashList as s (s.id)}
          <li>
            <button
              class="it"
              class:sel={selectedStash === s.id}
              title="stash@{`{${s.index}}`}: {s.message}"
              onclick={() => nav.selectStashFromDrawer(s)}
              oncontextmenu={(e) => openMenu(e, stashMenu(menus.refs(), s))}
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
  /* Global under `.side`: the sections that are their own components use the same rows. */
  .side :global {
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
      height: var(--row-h-sm, 22px);
      padding: 0 10px 0 calc(10px + var(--depth, 0) * 14px);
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
      display: inline-flex;
      align-items: center;
      background: transparent;
      height: 18px;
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
  }
</style>
