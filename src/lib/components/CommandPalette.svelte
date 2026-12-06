<script lang="ts">
  import { onMount } from "svelte";
  import { registerModal, useFocusTrap } from "$lib/modal.svelte";
  import {
    prefs,
    setDensity,
    setTheme,
    toggleIgnoreWhitespace,
    toggleSplit,
  } from "$lib/prefs.svelte";
  import Icon from "./Icon.svelte";

  export interface PaletteBranch {
    name: string;
    current: boolean;
  }

  export interface PaletteRepoActions {
    repoName: string;
    branches: PaletteBranch[];
    canPull: boolean;
    canPush: boolean;
    canStash: boolean;
    canUndo: boolean;
    canRedo: boolean;
    canFetch?: boolean;
    canNewBranch?: boolean;
    canFind?: boolean;
    canBranchOps?: boolean;
    onfetch: () => void;
    onpull: () => void;
    onpush: () => void;
    onstash: () => void;
    onundo: () => void;
    onredo: () => void;
    onnewbranch: () => void;
    oncheckout: (branch: string) => void;
    onmerge: (branch: string) => void;
    onrebase: (branch: string) => void;
    ondeletebranch: (branch: string) => void;
    onfind: () => void;
    onoplog: () => void;
    /** Opens the sidebar drawer; only while the window is too narrow for the sidebar. */
    onsidebar?: () => void;
    oncreatetag?: () => void;
    onoptimizegraph?: () => void;
    onlfsdownloads?: () => void;
    oncompare?: () => void;
    /** Show in Explorer / Open terminal / Open in editor for the repo. */
    launch?: { label: string; disabled?: boolean; run: () => void }[];
  }

  type BranchOp = "checkout" | "merge" | "rebase" | "delete";

  interface CommandItem {
    id: string;
    label: string;
    group: string;
    git?: string;
    hint?: string;
    disabled?: boolean;
    branchOp?: BranchOp;
    run?: () => void;
  }

  let {
    repo = null,
    onopenrepo,
    onscanfolder,
    onclone,
    onquickswitch,
    onshortcuts,
    onsettings,
    onclose,
  }: {
    repo?: PaletteRepoActions | null;
    onopenrepo: () => void;
    onscanfolder: () => void;
    onclone: () => void;
    onquickswitch: () => void;
    onshortcuts: () => void;
    onsettings: () => void;
    onclose: () => void;
  } = $props();

  /** Branches listed at most: type to narrow the rest. */
  const BRANCH_CAP = 50;
  let query = $state("");
  let branchOp = $state<{ op: BranchOp; title: string } | null>(null);
  let activeIdx = $state(0);
  let input = $state<HTMLInputElement | null>(null);
  let listEl = $state<HTMLUListElement | null>(null);
  let palEl = $state<HTMLElement | null>(null);
  const modal = registerModal(() => true);
  useFocusTrap(() => palEl, () => true);

  const branchOpsDisabled = $derived(repo?.canBranchOps === false);

  const commands = $derived.by((): CommandItem[] => {
    const items: CommandItem[] = [];
    if (repo) {
      items.push(
        { id: "fetch", label: "Fetch all remotes", group: repo.repoName, git: "git fetch --all", hint: "Ctrl+Shift+F", disabled: repo.canFetch === false, run: repo.onfetch },
        { id: "pull", label: "Pull current branch", group: repo.repoName, git: "git pull", hint: "Ctrl+Shift+L", disabled: !repo.canPull, run: repo.onpull },
        { id: "push", label: "Push current branch", group: repo.repoName, git: "git push", hint: "Ctrl+Shift+P", disabled: !repo.canPush, run: repo.onpush },
        { id: "stash", label: "Stash uncommitted changes…", group: repo.repoName, git: "git stash push", disabled: !repo.canStash, run: repo.onstash },
        { id: "checkout", label: "Checkout branch…", group: repo.repoName, git: "git switch <branch>", branchOp: "checkout", disabled: branchOpsDisabled },
        { id: "merge", label: "Merge branch into HEAD…", group: repo.repoName, git: "git merge <branch>", branchOp: "merge", disabled: branchOpsDisabled },
        { id: "rebase", label: "Rebase current branch onto…", group: repo.repoName, git: "git rebase <branch>", branchOp: "rebase", disabled: branchOpsDisabled },
        { id: "new-branch", label: "Create new branch…", group: repo.repoName, git: "git switch -c", hint: "Ctrl+B", disabled: repo.canNewBranch === false, run: repo.onnewbranch },
        ...(repo.oncreatetag ? [{ id: "new-tag", label: "Create tag…", group: repo.repoName, git: "git tag", run: repo.oncreatetag }] : []),
        { id: "delete-branch", label: "Delete branch…", group: repo.repoName, git: "git branch -d", branchOp: "delete", disabled: branchOpsDisabled },
        { id: "find", label: "Find in commit graph", group: repo.repoName, hint: "Ctrl+F", disabled: repo.canFind === false, run: repo.onfind },
        { id: "oplog", label: "Toggle operation history (Op log)", group: repo.repoName, hint: "Ctrl+3", run: repo.onoplog },
        ...(repo.onsidebar ? [{ id: "sidebar", label: "Show sidebar: branches, remotes, stashes", group: repo.repoName, hint: "Ctrl+Shift+B", run: repo.onsidebar }] : []),
        ...(repo.onoptimizegraph
          ? [{ id: "optimize-graph", label: "Optimize commit-graph cache", group: repo.repoName, git: "git commit-graph write", run: repo.onoptimizegraph }]
          : []),
        ...(repo.launch ?? []).map((l, i) => ({ id: `launch-${i}`, label: l.label, group: repo.repoName, disabled: l.disabled, run: l.run })),
        ...(repo.oncompare
          ? [{ id: "compare", label: "Compare two branches, tags or commits…", group: repo.repoName, git: "git diff A...B", run: repo.oncompare }]
          : []),
        ...(repo.onlfsdownloads
          ? [{ id: "lfs-downloads", label: "LFS downloads: choose what to download…", group: repo.repoName, git: "git lfs pull", run: repo.onlfsdownloads }]
          : []),
        { id: "undo", label: "Undo last repository action", group: repo.repoName, hint: "Ctrl+Z", disabled: !repo.canUndo, run: repo.onundo },
        { id: "redo", label: "Redo last undone action", group: repo.repoName, hint: "Ctrl+Y", disabled: !repo.canRedo, run: repo.onredo },
      );
    }
    items.push(
      {
        id: "toggle-split",
        label: `Diff layout: switch to ${prefs.split ? "unified" : "side-by-side split"}`,
        group: "View",
        hint: "Ctrl+D",
        run: toggleSplit,
      },
      {
        id: "toggle-ws",
        label: prefs.ignoreWhitespace ? "Diff: show whitespace changes" : "Diff: ignore whitespace changes",
        group: "View",
        run: toggleIgnoreWhitespace,
      },
      {
        id: "toggle-density",
        label: `Graph density: switch to ${prefs.density === "compact" ? "standard" : "compact"}`,
        group: "View",
        run: () => setDensity(prefs.density === "compact" ? "standard" : "compact"),
      },
      {
        id: "theme-cycle",
        label: `Theme: switch (current: ${prefs.theme})`,
        group: "View",
        run: () => {
          const order = ["system", "light", "dark"] as const;
          setTheme(order[(order.indexOf(prefs.theme) + 1) % order.length]);
        },
      },
      { id: "quick-switch", label: "Go to repository…", group: "Library", hint: "Ctrl+P", run: onquickswitch },
      { id: "open-repo", label: "Open local repository…", group: "Library", run: onopenrepo },
      { id: "scan-folder", label: "Scan folder for repositories…", group: "Library", run: onscanfolder },
      { id: "clone-repo", label: "Clone repository from URL…", group: "Library", git: "git clone", run: onclone },
      { id: "settings", label: "Open settings", group: "Application", hint: "Ctrl+,", run: onsettings },
      { id: "shortcuts", label: "Keyboard shortcuts", group: "Application", hint: "?", run: onshortcuts },
    );
    return items;
  });

  function fuzzyMatch(text: string, needle: string): number | null {
    const q = needle.trim().toLowerCase();
    if (!q) {
      return 0;
    }
    const hay = text.toLowerCase();
    const direct = hay.indexOf(q);
    if (direct >= 0) {
      return direct === 0 ? 100 : 80 - direct * 0.1;
    }
    let qi = 0;
    let score = 0;
    for (let i = 0; i < hay.length && qi < q.length; i++) {
      if (hay[i] === q[qi]) {
        score += i === 0 || hay[i - 1] === " " ? 5 : 2;
        qi++;
      }
    }
    return qi === q.length ? score : null;
  }

  const filteredCommands = $derived.by(() => {
    const scored: { item: CommandItem; score: number }[] = [];
    for (const item of commands) {
      const score = fuzzyMatch(`${item.group} ${item.label} ${item.git ?? ""}`, query);
      if (score !== null) {
        scored.push({ item, score: score - (item.disabled ? 50 : 0) });
      }
    }
    scored.sort((a, b) => b.score - a.score);
    return scored.map((s) => s.item);
  });

  const filteredBranches = $derived.by(() => {
    if (!repo || !branchOp) {
      return [];
    }
    const candidates = repo.branches.filter((b) => !b.current);
    // Capped: a repo with thousands of branches would draw them all on each keystroke.
    return candidates.filter((b) => fuzzyMatch(b.name, query) !== null).slice(0, BRANCH_CAP);
  });

  const itemCount = $derived(branchOp ? filteredBranches.length : filteredCommands.length);

  $effect(() => {
    if (itemCount === 0) {
      activeIdx = 0;
      return;
    }
    if (activeIdx >= itemCount) {
      activeIdx = itemCount - 1;
    }
    if (!branchOp && filteredCommands[activeIdx]?.disabled) {
      const firstEnabled = filteredCommands.findIndex((c) => !c.disabled);
      if (firstEnabled >= 0) {
        activeIdx = firstEnabled;
      }
    }
  });

  $effect(() => {
    void activeIdx;
    void branchOp;
    const opt = listEl?.querySelectorAll<HTMLElement>("[role='option']")[activeIdx];
    opt?.scrollIntoView?.({ block: "nearest" });
  });

  onMount(() => {
    requestAnimationFrame(() => input?.focus());
  });

  function stepSelection(dir: 1 | -1) {
    if (itemCount === 0) {
      return;
    }
    if (branchOp) {
      activeIdx = Math.min(itemCount - 1, Math.max(0, activeIdx + dir));
      return;
    }
    for (let idx = activeIdx + dir; idx >= 0 && idx < filteredCommands.length; idx += dir) {
      if (!filteredCommands[idx].disabled) {
        activeIdx = idx;
        return;
      }
    }
  }

  function activateCommand(item: CommandItem) {
    if (item.disabled) {
      return;
    }
    if (item.branchOp) {
      const titles: Record<BranchOp, string> = {
        checkout: "Checkout branch",
        merge: "Merge branch into HEAD",
        rebase: "Rebase current branch onto",
        delete: "Delete branch",
      };
      branchOp = { op: item.branchOp, title: titles[item.branchOp] };
      query = "";
      activeIdx = 0;
      input?.focus();
      return;
    }
    onclose();
    item.run?.();
  }

  function activateBranch(branch: PaletteBranch) {
    if (!repo || !branchOp) {
      return;
    }
    const op = branchOp.op;
    onclose();
    if (op === "checkout") {
      repo.oncheckout(branch.name);
    } else if (op === "merge") {
      repo.onmerge(branch.name);
    } else if (op === "rebase") {
      repo.onrebase(branch.name);
    } else if (op === "delete") {
      repo.ondeletebranch(branch.name);
    }
  }

  function onKeydown(event: KeyboardEvent) {
    if (event.key === "Escape") {
      if (!modal.isTop) {
        return;
      }
      event.preventDefault();
      onclose();
    } else if (event.key === "Backspace" && branchOp && query === "") {
      event.preventDefault();
      branchOp = null;
      activeIdx = 0;
    } else if (event.key === "ArrowDown") {
      event.preventDefault();
      stepSelection(1);
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      stepSelection(-1);
    } else if (event.key === "Enter") {
      event.preventDefault();
      if (branchOp) {
        const b = filteredBranches[activeIdx];
        if (b) {
          activateBranch(b);
        }
      } else {
        const c = filteredCommands[activeIdx];
        if (c) {
          activateCommand(c);
        }
      }
    }
  }
</script>

<div class="overlay" role="presentation" onclick={(e) => e.target === e.currentTarget && onclose()}>
  <div class="pal" bind:this={palEl} role="dialog" aria-modal="true" aria-label="Command palette" tabindex="-1" onkeydown={onKeydown}>
    <div class="search">
      {#if branchOp}
        <span class="step">{branchOp.title} ›</span>
      {:else}
        <span aria-hidden="true">›</span>
      {/if}
      <input
        bind:this={input}
        type="text"
        bind:value={query}
        placeholder={branchOp ? "Filter branch name… (Backspace to go back)" : "Type a command or git action…"}
        aria-label={branchOp ? `Filter ${branchOp.title}` : "Filter commands"}
      />
      <span class="ab"><Icon name="kEnter" /> run · Esc</span>
    </div>

    {#if branchOp}
      {#if filteredBranches.length === 0}
        <div class="empty ab">No matching branches</div>
      {:else}
        <ul bind:this={listEl} class="list" role="listbox" aria-label="Branches">
          {#each filteredBranches as b, i (b.name)}
            <li>
              <button
                type="button"
                class="bare row"
                class:active={i === activeIdx}
                role="option"
                aria-selected={i === activeIdx}
                onmouseenter={() => (activeIdx = i)}
                onclick={() => activateBranch(b)}
              >
                <span class="nm">{b.name}</span>
                {#if b.current}<span class="badge">current</span>{/if}
              </button>
            </li>
          {/each}
        </ul>
      {/if}
    {:else if filteredCommands.length === 0}
      <div class="empty ab">No matching commands</div>
    {:else}
      <ul bind:this={listEl} class="list" role="listbox" aria-label="Commands">
        {#each filteredCommands as c, i (c.id)}
          <li>
            <button
              type="button"
              class="bare row"
              class:active={i === activeIdx}
              disabled={c.disabled}
              role="option"
              aria-selected={i === activeIdx}
              onmouseenter={() => !c.disabled && (activeIdx = i)}
              onclick={() => activateCommand(c)}
            >
              <span class="cgrp">{c.group}</span>
              <span class="nm">{c.label}</span>
              {#if c.git}<code class="gitcmd">{c.git}</code>{/if}
              {#if c.hint}<span class="k">{c.hint}</span>{/if}
            </button>
          </li>
        {/each}
      </ul>
    {/if}
  </div>
</div>

<style>
  .overlay {
    position: fixed;
    inset: 0;
    background: rgba(15, 20, 28, 0.42);
    display: flex;
    justify-content: center;
    align-items: flex-start;
    padding-top: 11vh;
    z-index: 40;
  }
  .pal {
    width: min(640px, 92vw);
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 10px;
    box-shadow: 0 18px 46px rgba(0, 0, 0, 0.28);
    overflow: hidden;
  }
  .search {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 10px 12px;
    border-bottom: 1px solid var(--line);
  }
  .step {
    font: 600 11.5px var(--body);
    color: var(--l0);
    background: var(--sel);
    padding: 2px 7px;
    border-radius: 4px;
    white-space: nowrap;
  }
  .search input {
    flex: 1;
    border: 0;
    padding: 0;
    background: transparent;
    color: var(--fg);
    font: 13px var(--body);
    outline: none;
  }
  .search input:focus {
    background: transparent;
    border: 0;
  }
  .list {
    list-style: none;
    margin: 0;
    padding: 4px;
    max-height: 360px;
    overflow: auto;
  }
  .row {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 7px 10px;
    border-radius: 6px;
    text-align: left;
  }
  .row:disabled {
    opacity: 0.45;
  }
  .row.active {
    background: var(--sel);
  }
  .cgrp {
    min-width: 72px;
    font: 500 10.5px var(--mono);
    color: var(--muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .nm {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font: 500 12.5px var(--body);
  }
  .gitcmd {
    font: 10.5px var(--mono);
    color: var(--muted);
    background: var(--bg);
    border: 1px solid var(--line);
    border-radius: 4px;
    padding: 0 5px;
    white-space: nowrap;
  }
  .badge {
    font: 10px var(--mono);
    color: var(--l0);
  }
  .empty {
    padding: 14px 12px;
  }
</style>
