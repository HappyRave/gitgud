<script lang="ts" module>
  /** What the graph marks: matching rows (`file` when only a changed file's path matched), the query and the current match. */
  export type FindHits = { query: string; rows: ReadonlyMap<number, "text" | "file">; current: number | null };
</script>

<script lang="ts">
  import { onMount } from "svelte";
  import { graphFind, graphFindFiles } from "$lib/api";
  import { foldX } from "$lib/motion";
  import { getRepoProgress } from "$lib/repo/activity";
  import Icon from "./Icon.svelte";

  let {
    repoId,
    graphVersion,
    compact = false,
    hits = $bindable(null),
    onreveal,
    onclose,
  }: {
    repoId: number;
    /** A narrow header: the arrows fold (Enter / Shift+Enter still step) and the count reads `1/3`. */
    compact?: boolean;
    /** A rebuilt graph means new row numbers: search again. */
    graphVersion: number;
    hits?: FindHits | null;
    onreveal: (row: number) => void;
    onclose: () => void;
  } = $props();

  let query = $state("");
  const repoProgress = getRepoProgress();
  let textRows = $state<number[]>([]);
  let fileRows = $state<number[]>([]);
  /** Changed files still being searched. */
  let scanning = $state(false);
  /** Index into `matches`; -1 when nothing is revealed (after a rebuild). */
  let at = $state(-1);
  let error = $state<string | null>(null);
  let barEl = $state<HTMLDivElement | null>(null);
  let input = $state<HTMLInputElement | null>(null);
  let searched: string | null = null;

  const matches = $derived([...new Set([...textRows, ...fileRows])].sort((a, b) => a - b));

  /**
   * What the count says, and how wide it is in characters: sized for the total ("N of N"), so stepping
   * never changes it; the width eases when it does change, and an empty query takes no room.
   */
  const count = $derived.by((): { cur: string | null; rest: string; bad: boolean; chars: number } => {
    const dots = scanning ? 1 : 0;
    if (!query.trim()) {
      return { cur: null, rest: "", bad: false, chars: 0 };
    }
    if (error) {
      return { cur: null, rest: "error", bad: true, chars: 5 };
    }
    if (!matches.length) {
      const rest = scanning ? "" : compact ? "none" : "no match";
      return { cur: null, rest, bad: false, chars: rest.length + dots };
    }
    const total = String(matches.length);
    if (at < 0) {
      const rest = compact ? total : `${total} found`;
      return { cur: null, rest, bad: false, chars: rest.length + dots };
    }
    const rest = `${compact ? "/" : " of "}${total}`;
    return { cur: String(at + 1), rest, bad: false, chars: total.length + rest.length + dots };
  });

  const hitRows = $derived.by(() => {
    const rows = new Map<number, "text" | "file">();
    for (const r of fileRows) {
      rows.set(r, "file");
    }
    for (const r of textRows) {
      rows.set(r, "text");
    }
    return rows;
  });

  $effect(() => {
    const q = query.trim();
    hits = q ? { query: q, rows: hitRows, current: at >= 0 ? (matches[at] ?? null) : null } : null;
  });

  /** Ctrl+F again while open: back into the field. */
  export function focus() {
    input?.focus();
    input?.select();
  }

  onMount(focus);

  $effect(() => {
    const q = query.trim();
    void graphVersion;
    if (!q) {
      textRows = [];
      fileRows = [];
      scanning = false;
      error = null;
      searched = null;
      return;
    }
    // A rebuilt graph searches again without moving the selection: a background fetch must not take over the inspector.
    const reveal = q !== searched;
    searched = q;
    // A new query or a rebuilt graph (whose row numbers differ) makes an answer on its way stale.
    let stale = false;
    const fail = (err: unknown) => {
      if (!stale) {
        error = String(err);
        scanning = false;
      }
    };
    const timer = setTimeout(() => {
      scanning = true;
      const text = repoProgress.activity("Searching commits…", () => graphFind(repoId, q)).then((rows) => {
        if (stale) {
          return;
        }
        error = null;
        textRows = rows;
        fileRows = [];
        at = -1;
        if (reveal && rows.length) {
          at = 0;
          onreveal(rows[0]);
        }
      }, fail);
      repoProgress.activity("Searching files in history…", () => graphFindFiles(repoId, q)).then(async (rows) => {
        await text;
        if (stale) {
          return;
        }
        const current = at >= 0 ? matches[at] : null;
        fileRows = rows;
        scanning = false;
        if (current != null) {
          at = matches.indexOf(current);
        } else if (reveal && matches.length) {
          at = 0;
          onreveal(matches[0]);
        }
      }, fail);
    }, 150);
    return () => {
      stale = true;
      clearTimeout(timer);
    };
  });

  function step(delta: number) {
    if (matches.length === 0) {
      return;
    }
    at = at < 0 ? (delta > 0 ? 0 : matches.length - 1) : (at + delta + matches.length) % matches.length;
    onreveal(matches[at]);
  }

  function close() {
    hits = null;
    onclose();
  }

  function onKeydown(event: KeyboardEvent) {
    if (event.key === "Enter") {
      event.preventDefault();
      step(event.shiftKey ? -1 : 1);
    }
  }

  function onBarKeydown(event: KeyboardEvent) {
    if (event.key === "Escape" && barEl && event.target instanceof Node && barEl.contains(event.target)) {
      event.preventDefault();
      event.stopPropagation();
      close();
    }
  }
</script>

<svelte:window onkeydown={onBarKeydown} />

<div class="find" role="search" bind:this={barEl}>
  <Icon name="search" />
  <span class="field">
    <input
      bind:this={input}
      type="text"
      aria-label="Find commits"
      placeholder={compact ? "Find commits" : "Message, file, author, hash or branch"}
      bind:value={query}
      onkeydown={onKeydown}
    />
    <span class="count" class:shown={count.chars > 0} class:bad={count.bad} style:--cw="{count.chars}ch" aria-live="polite" title={error ?? undefined}
      >{#if count.cur}{#key count.cur}<span class="roll">{count.cur}</span>{/key}{/if}{count.rest}{#if scanning}<span class="scan" title="Searching changed files"
          >…</span
        >{/if}</span
    >
  </span>
  {#if !compact}
    <span class="navs" transition:foldX>
      <button class="bare nav" aria-label="Previous match" title="Shift+Enter" disabled={!matches.length} onclick={() => step(-1)}><Icon name="kUp" /></button>
      <button class="bare nav" aria-label="Next match" title="Enter" disabled={!matches.length} onclick={() => step(1)}><Icon name="kDown" /></button>
    </span>
  {/if}
  <button class="bare nav" aria-label="Close find" title="Esc" onclick={close}><Icon name="close" /></button>
</div>

<style>
  .find {
    flex: 1 1 auto;
    min-width: 0;
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 4px;
    text-transform: none;
    letter-spacing: 0;
    font: 12px var(--body);
    color: var(--muted);
  }
  /* The field takes the room the header has left, up to 340 px; the count sits inside it. */
  .field {
    flex: 0 1 340px;
    min-width: 0;
    display: flex;
    align-items: center;
    height: 22px;
    border: 1px solid var(--line);
    border-radius: 4px;
    background: var(--panel);
  }
  .field:focus-within {
    border-color: var(--l0);
  }
  input {
    border: 0;
    background: transparent;
    outline: none;
    flex: 1 1 auto;
    min-width: 0;
    height: 100%;
    padding: 0 6px;
    font: 12px var(--body);
    color: var(--fg);
  }
  input:focus {
    background: transparent;
    border: 0;
  }
  input::placeholder {
    color: var(--muted);
  }
  .count {
    flex: none;
    overflow: hidden;
    width: var(--cw);
    text-align: right;
    white-space: nowrap;
    font: 11px var(--mono);
    font-variant-numeric: tabular-nums;
    transition:
      width 0.26s cubic-bezier(0.2, 0.7, 0.2, 1),
      padding 0.26s cubic-bezier(0.2, 0.7, 0.2, 1);
  }
  .count.shown {
    padding-right: 6px;
  }
  .roll {
    display: inline-block;
    animation: roll 0.26s cubic-bezier(0.2, 0.7, 0.2, 1);
  }
  @keyframes roll {
    from {
      transform: translateY(60%);
      opacity: 0;
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .count {
      transition: none;
    }
    .roll,
    .scan {
      animation: none;
    }
  }
  .navs {
    display: inline-flex;
    gap: 4px;
  }
  .bad {
    color: var(--bad-ink);
  }
  .scan {
    animation: pulse 1s ease-in-out infinite;
  }
  @keyframes pulse {
    50% {
      opacity: 0.3;
    }
  }
  .nav {
    border: 0;
    background: transparent;
    padding: 0;
    height: auto;
    color: inherit;
    font: inherit;
    width: 20px;
    text-align: center;
    border-radius: 3px;
    cursor: default;
  }
  .nav:hover:not(:disabled) {
    background: var(--hover);
    color: var(--fg);
  }
  .nav:disabled {
    opacity: 0.4;
  }
</style>
