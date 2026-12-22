<script lang="ts">
  import type { LibraryRepo } from "$lib/api";
  import HostIcon from "$lib/components/chrome/HostIcon.svelte";
  import Icon from "$lib/components/chrome/Icon.svelte";
  import LockIcon from "$lib/components/chrome/LockIcon.svelte";
  import UnityIcon from "$lib/components/chrome/UnityIcon.svelte";
  import { changesTitle } from "$lib/library/filter";
  import { age, fullDate } from "$lib/time";

  let {
    repo,
    selected,
    isOpen,
    onselect,
    onopen,
    onmenu,
    onpin,
    onlocate,
    onremove,
    ondragstart,
    ondragend,
  }: {
    repo: LibraryRepo;
    selected: boolean;
    /** Open in a tab already. */
    isOpen: boolean;
    onselect: () => void;
    onopen: () => void;
    onmenu: (event: MouseEvent) => void;
    onpin: () => void;
    onlocate: () => void;
    onremove: () => void;
    ondragstart: () => void;
    ondragend: () => void;
  } = $props();

  const c = $derived(repo.cached);
  const missing = $derived(c?.missing ?? false);
</script>

<div
  class="lr"
  class:sel={selected}
  class:miss={missing}
  role="button"
  tabindex="0"
  draggable="true"
  {ondragstart}
  {ondragend}
  onclick={onselect}
  ondblclick={() => !missing && onopen()}
  onkeydown={(e) => {
    if (e.key === "Enter" && !missing) {
      onopen();
    }
  }}
  oncontextmenu={onmenu}
>
  <span class="st">
    {#if missing}
      <span class="bad" title="Repository folder missing"><Icon name="warning" /></span>
    {:else if c && c.dirtyCount > 0}
      <span class="dot" class:hollow={c.dirtyCount === c.untrackedCount} title={changesTitle(c)}></span>
    {:else if isOpen}
      <span class="ab" title="Open in tab"><Icon name="openTab" /></span>
    {/if}
  </span>
  <span class="nm">
    <button
      type="button"
      class="bare pin"
      class:pinned={repo.pinned}
      aria-label={repo.pinned ? `Unpin ${repo.name}` : `Pin ${repo.name}`}
      onclick={(e) => {
        e.stopPropagation();
        onpin();
      }}
      onkeydown={(e) => {
        if (e.key === "Enter" || e.key === " ") {
          e.stopPropagation();
        }
      }}
    >
      <Icon name={repo.pinned ? "star" : "starOutline"} />
    </button>
    <span class="rname">{repo.name}</span>
    {#if c?.isUnity}<span class="unity"><UnityIcon size={10} title="Unity project" /></span>{/if}
  </span>
  <span class="pa col-loc" title={repo.path}>
    {#if missing}
      <b class="bad">Not found at {repo.path}</b>
      ·
      <button
        type="button"
        class="bare link"
        onclick={(e) => {
          e.stopPropagation();
          onlocate();
        }}
        onkeydown={(e) => {
          if (e.key === "Enter" || e.key === " ") {
            e.stopPropagation();
          }
        }}>Locate…</button
      >
      ·
      <button
        type="button"
        class="bare link"
        onclick={(e) => {
          e.stopPropagation();
          onremove();
        }}>Remove from gitgud</button
      >
    {:else}
      {repo.path}
    {/if}
  </span>
  <span class="br col-branch">{c?.branch ?? "—"}</span>
  <span class="ch" title={c && c.dirtyCount > 0 ? changesTitle(c) : undefined}>
    {#if c && c.dirtyCount > c.untrackedCount}
      {c.dirtyCount} changed
    {:else if c && c.untrackedCount > 0}
      {c.untrackedCount} untracked
    {/if}
  </span>
  <span class="ab2" title={c?.fetchedAt ? `Last fetched ${age(c.fetchedAt)} ago` : undefined}>
    {#if c && (c.ahead || c.behind)}
      {#if c.ahead}<Icon name="kUp" />{c.ahead}
      {/if}{#if c.behind}<Icon name="kDown" />{c.behind}{/if}{#if c.behind && c.fetchedAt} · {age(c.fetchedAt)}{/if}
    {/if}
  </span>
  <span class="lk col-meta">{#if c && c.locksHeld > 0}<LockIcon size={10} /> {c.locksHeld}{/if}</span>
  <span class="la col-meta" title={c?.lastActivity ? fullDate(c.lastActivity) : undefined}>{c?.lastActivity ? age(c.lastActivity) : ""}</span>
  <span class="host col-meta">{#if c}<HostIcon host={c.host} />{/if}</span>
</div>

<style>
  .lr {
    display: grid;
    grid-template-columns: var(--lib-cols);
    align-items: center;
    /* The 8 px between columns is each cell's own padding, so a column folding to 0 leaves no gap (R15). */
    gap: 0;
    min-height: var(--row-h, 24px);
    padding: 2px 12px;
    border-bottom: 1px solid var(--line);
    font-size: 12px;
  }
  .lr:hover {
    background: var(--hover);
  }
  .lr.sel {
    background: var(--sel);
  }
  .lr.miss {
    opacity: 0.78;
  }
  .st {
    display: inline-flex;
    justify-content: center;
  }
  .dot {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--l0);
  }
  .dot.hollow {
    background: none;
    box-shadow: inset 0 0 0 1.5px var(--l0);
  }
  .nm {
    display: flex;
    align-items: center;
    gap: 5px;
    min-width: 0;
  }
  .rname {
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .pin {
    color: var(--muted);
    opacity: 0.45;
  }
  .pin.pinned,
  .lr:hover .pin {
    opacity: 1;
  }
  .pin.pinned {
    color: var(--l4);
  }
  .unity {
    display: inline-flex;
    color: var(--muted);
  }
  .pa,
  .br {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .pa {
    color: var(--muted);
  }
  .ch,
  .ab2,
  .lk,
  .la,
  .host {
    font: 11.5px var(--mono);
    color: var(--muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .host {
    display: flex;
    justify-content: flex-end;
  }
</style>
