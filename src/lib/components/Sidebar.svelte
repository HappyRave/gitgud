<script lang="ts">
  import { onDestroy, untrack } from "svelte";
  import { SvelteSet } from "svelte/reactivity";
  import { ArmedConfirm } from "$lib/armedConfirm.svelte";
  import { capFit, capFitRows } from "$lib/capFit";
  import { getRepoActions } from "$lib/repo/actions.svelte";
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
    type StashEntry,
    type TagInfo,
    type WorktreeInfo,
  } from "$lib/api";
  import { aheadBehind, branchTree, visibleRows } from "$lib/sidebar/tree";
  import { blocks, DrawnBlocks } from "$lib/drawnBlocks.svelte";
  import ContextMenu, { type MenuItem } from "./ContextMenu.svelte";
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
    merging = false,
    selectedStash = null,
    lfsInfo = null,
    locks = [],
    data = $bindable(null),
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
    selectedProposal = null,
    onselectproposal = actions?.selectProposalFromDrawer,
    onrejectproposals = actions?.rejectProposals,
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
    repoId: number;
    /** Changes after every write or outside change, so the lists reload. */
    revision: number;
    active?: boolean;
    busy?: boolean;
    refreshingLocks?: boolean;
    workingOpen?: boolean;
    changesCount?: number;
    oplogOpen?: boolean;
    /** A merge or rebase is in progress: no checkout, merge or rebase. */
    merging?: boolean;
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
    selectedProposal?: string | null;
    onselectproposal?: (id: string) => void;
    onrejectproposals?: (ids: string[]) => void;
    stacks?: BranchStack[];
    onrestack?: (topBranch: string, onto: string) => void;
    onopenstackpr?: (url: string) => void;
    worktrees?: WorktreeInfo[];
    onproposeworktree?: (wt: WorktreeInfo) => void;
  } = $props();

  let error = $state<string | null>(null);
  let stashList = $state<StashEntry[]>([]);
  let stashError = $state<string | null>(null);
  /** Bumped by Retry, to read the lists again. */
  let retries = $state(0);
  const collapsed = new SvelteSet<string>();
  const openRemotes = new SvelteSet<string>();
  /** The remotes and their open branch lists as rows, drawn as they near the view: an open remote can hold thousands. */
  const remoteRows = $derived(
    (data?.remotes ?? []).flatMap((r) => [
      { kind: "remote" as const, remote: r.name },
      ...(openRemotes.has(r.name) ? r.branches.map((name) => ({ kind: "branch" as const, remote: r.name, name })) : []),
    ]),
  );
  const remoteBlocks = $derived(blocks(remoteRows, 200));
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

  let menu = $state<{ x: number; y: number; items: MenuItem[] } | null>(null);
  const current = $derived(data?.local.find((b) => b.current)?.name ?? null);

  function menuPosition(event: MouseEvent) {
    // Shift+F10 / the menu key fire it with no pointer position: open under the row.
    const rect = (event.currentTarget as HTMLElement).getBoundingClientRect();
    const fromKeyboard = event.clientX === 0 && event.clientY === 0;
    return { x: fromKeyboard ? rect.left + 16 : event.clientX, y: fromKeyboard ? rect.bottom : event.clientY };
  }

  function openLocalMenu(event: MouseEvent, branch: Branch) {
    event.preventDefault();
    const items: MenuItem[] = [
      { label: `Check out ${branch.name}`, hint: "Dbl-click", disabled: busy || merging || branch.current, run: () => oncheckout(branch.name) },
      {
        label: current ? `Merge ${branch.name} into ${current}…` : `Merge ${branch.name}…`,
        disabled: busy || merging || !current || branch.current,
        run: () => onmerge(branch.name),
      },
      {
        label: current ? `Rebase ${current} onto ${branch.name}…` : `Rebase onto ${branch.name}…`,
        disabled: busy || merging || !current || branch.current,
        run: () => onrebase(branch.name),
      },
    ];
    if (oncompare && current && !branch.current) {
      items.push({ label: `Compare with ${current}`, run: () => oncompare(branch.name) });
    }
    if (oncreatebranch) {
      items.push({ label: `New branch from ${branch.name}…`, disabled: busy || merging, run: () => oncreatebranch(branch.name) });
    }
    if (onrenamebranch) {
      items.push({ label: "Rename…", hint: "F2", disabled: busy || merging, run: () => onrenamebranch(branch.name) });
    }
    if (onsetupstream) {
      if (branch.upstream) {
        items.push({ label: `Unset upstream (${branch.upstream})`, disabled: busy, run: () => onsetupstream(branch.name, null) });
      } else {
        const candidate = data?.remotes.flatMap((r) => r.branches.filter((rb) => rb === `${r.name}/${branch.name}`))[0];
        if (candidate) {
          items.push({ label: `Set upstream to ${candidate}`, disabled: busy, run: () => onsetupstream(branch.name, candidate) });
        }
      }
    }
    if (onopenpr && (branch.upstream || (data?.remotes.length ?? 0) > 0)) {
      items.push({ label: "Open Pull Request", external: true, run: () => onopenpr(branch.name) });
    }
    if (ondeletebranch) {
      items.push({ label: `Delete ${branch.name}`, hint: "Del", disabled: busy || merging || branch.current, run: () => ondeletebranch(branch.name) });
    }
    menu = { ...menuPosition(event), items };
  }

  function openRemoteMenu(event: MouseEvent, branch: string, remoteName: string) {
    event.preventDefault();
    const items: MenuItem[] = [];
    if (oncheckoutremote) {
      items.push({ label: `Check out ${branch}…`, disabled: busy || merging, run: () => oncheckoutremote(branch) });
    }
    items.push({
      label: current ? `Merge ${branch} into ${current}…` : `Merge ${branch}…`,
      disabled: busy || merging || !current,
      run: () => onmerge(branch),
    });
    items.push({
      label: current ? `Rebase ${current} onto ${branch}…` : `Rebase onto ${branch}…`,
      disabled: busy || merging || !current,
      run: () => onrebase(branch),
    });
    if (oncompare && current) {
      items.push({ label: `Compare with ${current}`, run: () => oncompare(branch) });
    }
    if (ondeletebranch) {
      const short = branch.slice(remoteName.length + 1);
      items.push({ label: `Delete ${branch}…`, disabled: busy || merging, run: () => ondeletebranch(short, remoteName) });
    }
    menu = { ...menuPosition(event), items };
  }

  function openStashMenu(event: MouseEvent, entry: StashEntry) {
    event.preventDefault();
    const items: MenuItem[] = [];
    if (onstashpop) {
      items.push({ label: "Pop stash", disabled: busy || merging, run: () => onstashpop(entry.index) });
    }
    if (onstashapply) {
      items.push({ label: "Apply stash", disabled: busy || merging, run: () => onstashapply(entry.index) });
    }
    if (onstashdrop) {
      items.push({ label: "Drop stash", disabled: busy, run: () => onstashdrop(entry.index) });
    }
    if (items.length > 0) {
      menu = { ...menuPosition(event), items };
    }
  }

  function openTagMenu(event: MouseEvent, tag: TagInfo) {
    event.preventDefault();
    const items: MenuItem[] = [];
    if (onselecttag) {
      items.push({ label: `Jump to ${tag.shortTarget}`, run: () => onselecttag(tag.target) });
    }
    if (oncomparetag) {
      items.push({ label: `Compare ${tag.name} with ${current ?? "HEAD"}`, run: () => oncomparetag(tag.name) });
    }
    if (onpushtag) {
      for (const remote of data?.remotes ?? []) {
        items.push({
          label: `Push tag to ${remote.name}`,
          disabled: busy,
          run: () => onpushtag(remote.name, tag.name),
        });
      }
    }
    if (ondeletetag) {
      items.push({ label: `Delete tag ${tag.name}`, disabled: busy, run: () => ondeletetag(tag.name) });
    }
    if (ondeleteremotetag) {
      for (const remote of data?.remotes ?? []) {
        items.push({
          label: `Delete tag ${tag.name} on ${remote.name}…`,
          disabled: busy,
          run: () => ondeleteremotetag(remote.name, tag.name),
        });
      }
    }
    if (items.length > 0) {
      menu = { ...menuPosition(event), items };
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
  /** Which reject button waits for its second click. */
  const armed = new ArmedConfirm<"picked" | "all">();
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

  {#if proposals.length > 0}
    <section aria-label="Inbox">
      <h3>
        Inbox <span class="ct">{proposals.length}</span>
        {#if onrejectproposals}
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
      </ul>
    </section>
  {/if}

  {#if worktrees.length > 0}
    <section aria-label="Agent Worktrees">
      <h3>Agent Worktrees <span class="ct">{worktrees.length}</span></h3>
      <ul>
        {#each worktrees as wt (wt.path)}
          {@const label = wt.branch ?? wt.path.split(/[\\/]/).pop() ?? wt.path}
          <li>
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
            <button class="it" title="{node.path}/" aria-expanded={!collapsed.has(node.path)} onclick={() => toggleSet(collapsed, node.path)}>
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
              oncontextmenu={(e) => openLocalMenu(e, branch)}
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
          <div class="stack-head">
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
              <li>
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
          {#each block as row (row.kind === "remote" ? `remote ${row.remote}` : row.name)}
            {#if row.kind === "remote"}
              <li>
                <button class="it" aria-expanded={openRemotes.has(row.remote)} onclick={() => toggleSet(openRemotes, row.remote)}>
                  <span class="ic"><Icon name={openRemotes.has(row.remote) ? "chevronDown" : "chevronRight"} /></span><span class="nm">{row.remote}</span>
                </button>
              </li>
            {:else}
              <li style:--depth={1}>
                <button class="it leaf" title="{row.name} · right-click for actions" oncontextmenu={(e) => openRemoteMenu(e, row.name, row.remote)}>
                  <span class="ic"></span><span class="nm">{row.name.slice(row.remote.length + 1)}</span>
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
                oncontextmenu={(e) => openTagMenu(e, tag)}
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
              oncontextmenu={(e) => openStashMenu(e, s)}
            >
              <span class="ic"><Icon name="stash" /></span><span class="nm">{s.message}</span>
            </button>
          </li>
        {/each}
      </ul>
    </section>
  {/if}

  {#if lfsInfo?.supportsLocks && (locks.length > 0 || lfsInfo.trackedPatterns.length > 0)}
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
            <li>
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
  <ContextMenu x={menu.x} y={menu.y} items={menu.items} onclose={() => (menu = null)} />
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
  .hact.armed {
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
