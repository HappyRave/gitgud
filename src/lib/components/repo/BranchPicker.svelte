<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import { branchTimes, type Branches } from "$lib/api";
  import { markRuns } from "$lib/changes/filter";
  import { dismissOnOutside } from "$lib/dismiss";
  import { PickList } from "$lib/pickList.svelte";
  import { pickRows, type PickRow } from "$lib/refs/pickBranch";
  import { age } from "$lib/time";
  import Icon from "$lib/components/chrome/Icon.svelte";

  let {
    repoId,
    branches,
    anchor,
    oncheckout,
    oncheckoutremote,
    onnewbranch,
    onclose,
  }: {
    repoId: number;
    branches: Branches;
    /** The pill it opens under. */
    anchor: HTMLElement;
    oncheckout: (branch: string) => void;
    /** `remote`: `origin/feature/login`; `local`: the branch to create for it. */
    oncheckoutremote: (remote: string, local: string) => void;
    onnewbranch: (name: string) => void;
    onclose: () => void;
  } = $props();

  const WIDTH = 400;
  const VISIBLE_CAP = 200;

  let query = $state("");
  let times = $state.raw<Record<string, number>>({});
  let input = $state<HTMLInputElement | null>(null);

  const found = $derived(pickRows(branches, query));
  const shown = $derived(found.rows.slice(0, VISIBLE_CAP));
  const name = $derived(query.trim());
  /** The last entry, "New branch…". */
  const NEW = "new";
  const picks = new PickList<PickRow | typeof NEW>(() => [...shown, NEW], pick);
  const at = $derived.by(() => {
    const r = anchor.getBoundingClientRect();
    return { x: Math.max(8, Math.min(r.left, window.innerWidth - WIDTH - 8)), y: r.bottom + 4 };
  });

  onMount(() => {
    input?.focus();
    branchTimes(repoId).then(
      (t) => (times = t),
      (err) => console.error("branch times:", err),
    );
  });

  // Its pill can go first, as when a rebase starts: the keys must not wait for a list that is gone.
  onDestroy(() => onclose());

  function pick(row: PickRow | typeof NEW) {
    onclose();
    if (row === NEW) {
      onnewbranch(name);
    } else if (row.remote) {
      oncheckoutremote(row.remote, row.label);
    } else {
      oncheckout(row.label);
    }
  }

  function onKeydown(event: KeyboardEvent) {
    if (event.key === "Escape") {
      onclose();
      anchor.focus();
    } else if (event.ctrlKey && !event.shiftKey && event.key.toLowerCase() === "b") {
      pick(NEW);
    } else if (!picks.onkeydown(event)) {
      return;
    }
    event.preventDefault();
    event.stopPropagation();
  }
</script>

<svelte:window onblur={onclose} onresize={onclose} />

<div
  class="picker"
  role="dialog"
  aria-label="Switch branch"
  tabindex="-1"
  {@attach picks.follow}
  {@attach dismissOnOutside(onclose, { inside: () => [anchor], escape: false })}
  style:left="{at.x}px"
  style:top="{at.y}px"
  style:--w="{WIDTH}px"
  onkeydown={onKeydown}
>
  <div class="search search-box">
    <Icon name="search" />
    <input bind:this={input} type="text" bind:value={query} oninput={() => picks.go(0)} placeholder="Switch to a branch, or name a new one" aria-label="Find a branch" />
    <span class="n">{found.rows.length === found.total ? found.total : `${found.rows.length} of ${found.total}`}</span>
  </div>
  <ul role="listbox" aria-label="Branches">
    {#each shown as row, i (row.ref)}
      {#if row.group !== shown[i - 1]?.group}
        <li class="lab" role="presentation">{row.group}</li>
      {/if}
      <li>
        <button type="button" class="bare row" class:active={i === picks.at} class:remote={row.remote} role="option" aria-selected={i === picks.at} title={row.remote ?? row.label} onmouseenter={() => picks.go(i)} onclick={() => pick(row)}>
          <span class="nm">{#each markRuns(row.label, found.words) as run, r (r)}{#if run.hit}<mark>{run.text}</mark>{:else}{run.text}{/if}{/each}</span>
          <span class="k">{times[row.ref] ? age(times[row.ref]) : ""}{#if i === picks.at}<span class="do"><Icon name="kEnter" /> check out</span>{/if}</span>
        </button>
      </li>
    {:else}
      <li class="none" role="presentation">{found.total ? `No other branch matches “${name}”.` : "No other branches"}</li>
    {/each}
    {#if found.rows.length > VISIBLE_CAP}
      <li class="none" role="presentation">{VISIBLE_CAP} of {found.rows.length} shown. Type to filter.</li>
    {/if}
  </ul>
  <button type="button" class="bare row new" class:active={picks.at === shown.length} role="option" aria-selected={picks.at === shown.length} onmouseenter={() => picks.go(shown.length)} onclick={() => pick(NEW)}>
    <span class="nm">{name ? `New branch “${name}”…` : "New branch…"}</span>
    <span class="k">Ctrl+B</span>
  </button>
</div>

<style>
  .picker {
    position: fixed;
    z-index: var(--z-menu);
    width: min(var(--w), 100vw - 16px);
    max-height: min(480px, 100vh - 100px);
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    padding: 8px;
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 8px;
    box-shadow: var(--shadow-pop);
  }
  .search {
    padding: 6px 10px;
    border: 1px solid var(--l0);
    border-radius: 6px;
    background: var(--bg);
    flex: none;
  }
  .search input {
    background: transparent;
  }
  .n,
  .k {
    font: 10.5px var(--mono);
    color: var(--muted);
    white-space: nowrap;
    flex: none;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0 0 4px;
    overflow-y: auto;
    min-height: 0;
  }
  .lab {
    padding: 8px 10px 3px;
    font: 600 10px var(--mono);
    letter-spacing: 0.05em;
    text-transform: uppercase;
    color: var(--muted);
  }
  .none {
    padding: 10px 10px 6px;
    color: var(--muted);
    font-size: 12px;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 12px;
    width: 100%;
    height: 26px;
    padding: 0 10px;
    border-radius: 4px;
    text-align: left;
    cursor: default;
    flex: none;
  }
  .row.active {
    background: var(--sel);
  }
  .nm {
    flex: 1;
    min-width: 0;
    overflow-x: clip;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .remote .nm {
    color: var(--muted);
  }
  mark {
    color: var(--fg);
    background: color-mix(in srgb, var(--l4) 45%, transparent);
    border-radius: 2px;
  }
  .do {
    margin-left: 8px;
  }
  .new {
    margin-top: 4px;
    position: relative;
  }
  .new::before {
    content: "";
    position: absolute;
    top: -4px;
    left: 0;
    right: 0;
    border-top: 1px solid var(--line);
  }
</style>
