<script lang="ts">
  import { worktreeFileDiff, worktreeUnityDiff, type Hunk, type LineSelect, type Side } from "$lib/api";
  import { prefs, setDiffLayout, toggleIgnoreWhitespace } from "$lib/prefs.svelte";
  import { type LineAction } from "./DiffView.svelte";
  import FileDiffPane from "./FileDiffPane.svelte";
  import Icon from "./Icon.svelte";
  import ViewSwitch from "./ViewSwitch.svelte";

  let {
    repoId,
    path,
    side,
    revision,
    perHunk,
    busy = false,
    onhunk,
    onlines,
    onhistory,
    onblame,
  }: {
    repoId: number;
    path: string;
    side: Side;
    /** Changes whenever the status was re-read, so the diff is too. */
    revision: number;
    /** Whether hunks can be staged one by one (not for new, deleted or binary files). */
    perHunk: boolean;
    busy?: boolean;
    onhunk: (action: "stage" | "unstage" | "discard", hunk: Hunk) => void;
    onlines?: (action: "stage" | "unstage" | "discard", select: LineSelect) => void;
    onhistory?: (path: string) => void;
    onblame?: (path: string) => void;
  } = $props();

  const actions = $derived(
    !perHunk
      ? []
      : side === "staged"
        ? [{ label: "Unstage hunk", key: "U", run: (h: Hunk) => onhunk("unstage", h) }]
        : [
            { label: "Discard hunk", key: "⌫", run: (h: Hunk) => onhunk("discard", h) },
            { label: "Stage hunk", key: "S", run: (h: Hunk) => onhunk("stage", h) },
          ],
  );

  const pluralLines = (verb: string) => (n: number) => `${verb} ${n} ${n === 1 ? "line" : "lines"}`;

  const lineActions = $derived<LineAction[]>(
    !perHunk || !onlines
      ? []
      : side === "staged"
        ? [{ label: pluralLines("Unstage"), run: (s: LineSelect) => onlines("unstage", s) }]
        : [
            { label: pluralLines("Discard"), run: (s: LineSelect) => onlines("discard", s) },
            { label: pluralLines("Stage"), run: (s: LineSelect) => onlines("stage", s) },
          ],
  );

  const sides = $derived(
    side === "staged"
      ? { before: { label: "HEAD", at: { at: "head" as const } }, after: { label: "Staged", at: { at: "index" as const } } }
      : { before: { label: "Index", at: { at: "index" as const } }, after: { label: "On disk", at: { at: "worktree" as const } } },
  );

  /** The text diff's hunks while it is what shows. */
  let hunks = $state.raw<Hunk[]>([]);
  /** The hunk Alt+↑↓ moved to; S / U / ⌫ act on it. */
  let focused = $state(0);
  /** Whether the diff shows side by side (Auto decides by the pane's width). */
  let split = $state(false);

  $effect(() => {
    void repoId;
    void path;
    void side;
    focused = 0;
  });

  $effect(() => {
    focused = Math.min(focused, Math.max(0, hunks.length - 1));
  });

  /** Runs a hunk key; false when it doesn't apply here (wrong side, no hunks). */
  export function hunkKey(action: "next" | "prev" | "stage" | "unstage" | "discard"): boolean {
    if (!perHunk || hunks.length === 0) {
      return false;
    }
    if (action === "next" || action === "prev") {
      focused = Math.max(0, Math.min(hunks.length - 1, focused + (action === "next" ? 1 : -1)));
      return true;
    }
    const allowed = side === "staged" ? action === "unstage" : action !== "unstage";
    if (!allowed || busy) {
      return false;
    }
    onhunk(action, hunks[focused]);
    return true;
  }
</script>

<section
  class="working-diff"
  aria-label="{side === 'staged' ? 'Staged' : 'Unstaged'} changes in {path}"
>
  <h3 class="dh">
    <span class="run named"><span class="name">{path}</span> <span class="side">{side === "staged" ? "staged" : "unstaged"}</span></span>
    <span class="keys">
      {#if perHunk && hunks.length > 1}Alt+<Icon name="kUpDown" /> hunks ·{/if}
      <ViewSwitch {path} />
      {#if onhistory}
        <button type="button" class="bare mode" title="File history" onclick={() => onhistory(path)}>History</button> ·
      {/if}
      {#if onblame}
        <button type="button" class="bare mode" title="Annotate (git blame)" onclick={() => onblame(path)}>Blame</button> ·
      {/if}
      <button
        type="button"
        class="bare mode"
        class:active={prefs.ignoreWhitespace}
        aria-pressed={prefs.ignoreWhitespace}
        title="Ignore whitespace changes"
        onclick={toggleIgnoreWhitespace}>±ws</button
      >
      ·
      <button type="button" class="bare mode" title="Ctrl+D" onclick={() => setDiffLayout(split ? "unified" : "split")}
        >{split ? "split" : "unified"} · Ctrl+D</button
      >
    </span>
  </h3>
  <FileDiffPane
    {repoId}
    {path}
    version={side}
    bust={revision}
    load={(ws) => worktreeFileDiff(repoId, path, side, ws)}
    loadUnity={() => worktreeUnityDiff(repoId, path, side)}
    before={sides.before}
    after={sides.after}
    {busy}
    hunkActions={actions}
    {lineActions}
    focused={perHunk ? focused : null}
    bind:hunks
    bind:split
  />
</section>

<style>
  .working-diff {
    display: flex;
    flex-direction: column;
    min-height: 0;
    border-top: 1px solid var(--line);
  }
  .dh {
    display: flex;
    align-items: center;
    gap: 8px;
    min-height: 28px;
    margin: 0;
    padding: 0 10px;
    background: var(--bg);
    border-bottom: 1px solid var(--line);
    font: 600 12px var(--body);
  }
  .named,
  .name {
    min-width: 0;
  }
  .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .side,
  .keys {
    color: var(--muted);
    font: 11px var(--mono);
    white-space: nowrap;
  }
  .keys {
    margin-left: auto;
  }
  .mode {
    border: 0;
    background: transparent;
    padding: 0;
    height: auto;
    font: inherit;
    color: inherit;
    cursor: default;
  }
  .mode:hover {
    color: var(--fg);
    text-decoration: underline;
  }
  .mode.active {
    color: var(--l0);
    font-weight: 700;
  }
</style>
