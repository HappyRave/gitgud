<script lang="ts">
  import { worktreeFileDiff, worktreeUnityDiff, type Hunk, type LineSelect, type Side } from "$lib/api";
  import DiffBar from "./DiffBar.svelte";
  import { prefs } from "$lib/prefs.svelte";
  import { type HunkAction, type LineAction } from "./DiffView.svelte";
  import FileDiffPane from "./FileDiffPane.svelte";
  import { provideViewerSlot } from "$lib/viewers/slot.svelte";

  provideViewerSlot();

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
    onback,
    onexpand,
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
    /** The diff covers the file lists: back to them. */
    onback?: () => void;
    /** Gives the diff the lists' room. */
    onexpand?: () => void;
  } = $props();

  // The hunks shown ignore whitespace, but staging applies git's exact hunks: they would not match.
  const off = $derived(prefs.ignoreWhitespace ? "Show whitespace changes to stage hunks or lines" : undefined);

  const actions = $derived<HunkAction[]>(
    !perHunk
      ? []
      : side === "staged"
        ? [{ label: "Unstage hunk", key: "U", off, run: (h: Hunk) => onhunk("unstage", h) }]
        : [
            { label: "Discard hunk", key: "⌫", off, run: (h: Hunk) => onhunk("discard", h) },
            { label: "Stage hunk", key: "S", off, run: (h: Hunk) => onhunk("stage", h) },
          ],
  );

  const pluralLines = (verb: string) => (n: number) => `${verb} ${n} ${n === 1 ? "line" : "lines"}`;

  const lineActions = $derived<LineAction[]>(
    !perHunk || !onlines || off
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

  let diffPane = $state<ReturnType<typeof FileDiffPane> | null>(null);
  /** The text diff's hunks while it is what shows. */
  const hunks = $derived<Hunk[]>(diffPane?.getHunks() ?? []);
  /** The hunk Alt+↑↓ moved to; S / U / ⌫ act on it. */
  let focused = $state(0);
  /** Whether the diff shows side by side (Auto decides by the pane's width). */
  const split = $derived(diffPane?.isSplit() ?? false);
  const text = $derived(diffPane?.isText() ?? false);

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
    if (!allowed || busy || off) {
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
  <DiffBar
    {path}
    tag={side === "staged" ? "staged" : null}
    {text}
    {split}
    onhistory={onhistory && (() => onhistory(path))}
    onblame={onblame && (() => onblame(path))}
    {onback}
    {onexpand}
  />
  <FileDiffPane
    bind:this={diffPane}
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
  />
</section>

<style>
  .working-diff {
    display: flex;
    flex-direction: column;
    min-height: 0;
    border-top: 1px solid var(--line);
  }
</style>
