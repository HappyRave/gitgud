<script lang="ts">
  import { SvelteMap } from "svelte/reactivity";
  import { tick, untrack, type Snippet } from "svelte";
  import { conflictText, type Chunk, type ConflictText } from "$lib/api";
  import { failure } from "$lib/failure";
  import { conflictKey } from "$lib/keys";
  import { HeldPicks, type TextPicks } from "$lib/merge/heldPicks";
  import { conflictIndices, describePicks, foldSame, pickLines, resultText, type Pick } from "$lib/merge/resolve";
  import { blocks, DrawnBlocks } from "$lib/drawnBlocks.svelte";
  import { getRepoProgress } from "$lib/repo/activity";
  import { plural } from "$lib/text";
  import { sameData } from "$lib/util";
  import { whileFresh } from "$lib/whileFresh";
  import FileName from "$lib/components/chrome/FileName.svelte";
  import Icon from "$lib/components/chrome/Icon.svelte";
  import LongText, { LONG_TEXT } from "$lib/components/chrome/LongText.svelte";

  let {
    repoId,
    path,
    revision,
    note = null,
    tools,
    yoursLabel,
    theirsLabel,
    busy = false,
    suspended = false,
    held = new HeldPicks(),
    onsave,
    onunmergeable,
  }: {
    repoId: number;
    path: string;
    revision: number;
    /** Why this view shows rather than a better one. */
    note?: string | null;
    /** More controls for the file's bar. */
    tools?: Snippet;
    yoursLabel: string;
    theirsLabel: string;
    busy?: boolean;
    suspended?: boolean;
    /** The file's picks, kept by the parent while another file shows. */
    held?: TextPicks;
    onsave: (content: string, how: string) => void;
    /** The file can't be merged as text (binary, deleted on one side): pick a side instead. */
    onunmergeable: (path: string) => void;
  } = $props();

  type ConflictChunk = Extract<Chunk, { kind: "conflict" }>;

  let text = $state.raw<ConflictText | null>(null);
  let error = $state<string | null>(null);
  const repoProgress = getRepoProgress();
  const picks = $derived(held.picks);
  /** Lines a first click adds to a folded run, and lines a conflict's side shows at first: a chunk can be the whole file. */
  const STEP = 400;
  /** Lines the user added to a chunk, by chunk index: its three columns grow together, ten times further per click. */
  const opened = new SvelteMap<number, number>();
  const nextStep = (chunk: number) => (opened.get(chunk) ?? 0) * 9 || STEP;
  const open = (chunk: number) => opened.set(chunk, (opened.get(chunk) ?? 0) + nextStep(chunk));
  const CHUNK_BLOCK = 80;
  const chunkBlocks = $derived(text ? blocks(text.chunks.map((chunk, i) => ({ chunk, i })), CHUNK_BLOCK) : []);
  const chunksShown = new DrawnBlocks();
  $effect(() => {
    void text;
    untrack(() => chunksShown.reset());
  });
  $effect(() => {
    if (body) {
      return chunksShown.watch(body);
    }
  });
  $effect(() => {
    const chunkIdx = conflicts[current];
    if (chunkIdx !== undefined) {
      untrack(() => chunksShown.draw(Math.floor(chunkIdx / CHUNK_BLOCK)));
    }
  });
  let current = $state(0);
  let editing = $state<{ chunk: number; value: string } | null>(null);
  let body = $state<HTMLElement | null>(null);

  const conflicts = $derived(text ? conflictIndices(text.chunks) : []);
  /** Each conflict chunk's place among the conflicts, by chunk index. */
  const conflictPos = $derived(new Map(conflicts.map((chunk, pos) => [chunk, pos])));
  const picked = $derived(conflicts.filter((i) => picks.has(i)).length);
  const complete = $derived(!!text && picked === conflicts.length);

  /** First result line number of each chunk (unpicked conflicts add none). */
  const starts = $derived.by(() => {
    const out: number[] = [];
    let n = 1;
    for (const [i, chunk] of (text?.chunks ?? []).entries()) {
      out.push(n);
      const pick = picks.get(i);
      n += chunk.kind === "same" ? chunk.lines.length : pick ? pickLines(chunk, pick).length : 0;
    }
    return out;
  });

  let loadedKey = "";
  $effect(() => {
    const file = path;
    const fileKey = `${repoId}:${file}`;
    void revision;
    untrack(() => {
      error = null;
      if (fileKey !== loadedKey) {
        loadedKey = fileKey;
        text = null;
        opened.clear();
        editing = null;
        current = 0;
      }
    });
    return whileFresh(
      repoProgress.activity("Loading conflict…", () => conflictText(repoId, file)),
      (t) => {
        if (!sameData(held.on, t)) {
          picks.clear();
          opened.clear();
          editing = null;
          current = 0;
          held.on = t;
        }
        text = held.on;
      },
      (err) => {
        const { kind, message } = failure(err);
        if (kind === "notText") {
          onunmergeable(file);
        } else {
          error = message;
        }
      },
    );
  });

  async function focusConflict(pos: number) {
    current = Math.max(0, Math.min(conflicts.length - 1, pos));
    await tick();
    body?.querySelector(`[data-conflict="${current}"]`)?.scrollIntoView?.({ block: "center" });
  }

  /** Picks for the current hunk, then moves on to the next one without a pick. */
  function choose(pick: Pick, pos = current) {
    const chunk = conflicts[pos];
    if (chunk === undefined) {
      return;
    }
    picks.set(chunk, pick);
    const next = conflicts.findIndex((i, p) => p > pos && !picks.has(i));
    if (next >= 0) {
      focusConflict(next);
    } else {
      current = pos;
    }
  }

  function startEdit(pos = current) {
    const chunkIndex = conflicts[pos];
    const chunk = text?.chunks[chunkIndex] as ConflictChunk | undefined;
    if (!chunk) {
      return;
    }
    current = pos;
    const pick = picks.get(chunkIndex);
    const lines = pick ? pickLines(chunk, pick) : [...chunk.yours, ...chunk.theirs];
    editing = { chunk: chunkIndex, value: lines.join("\n") };
    tick().then(() => body?.querySelector<HTMLTextAreaElement>("textarea")?.focus());
  }

  function finishEdit() {
    if (!editing) {
      return;
    }
    const lines = editing.value === "" ? [] : editing.value.split(/\r?\n/);
    const pos = conflictPos.get(editing.chunk) ?? -1;
    editing = null;
    choose({ kind: "edited", lines }, pos);
  }

  function onEditKey(event: KeyboardEvent) {
    if (event.key === "Escape") {
      event.preventDefault();
      editing = null;
    } else if (event.key === "Enter" && event.ctrlKey) {
      event.preventDefault();
      finishEdit();
    }
  }

  function save() {
    const result = text && !busy ? resultText(text, picks) : null;
    if (result === null) {
      return;
    }
    onsave(result, describePicks(conflicts.map((i) => picks.get(i)!)));
  }

  function onKeydown(event: KeyboardEvent) {
    if (suspended) {
      return;
    }
    const action = conflictKey(event);
    if (!action || !text) {
      return;
    }
    event.preventDefault();
    switch (action) {
      case "yours":
      case "theirs":
      case "both":
        choose({ kind: action });
        break;
      case "edit":
        startEdit();
        break;
      case "next":
        focusConflict(current + 1);
        break;
      case "prev":
        focusConflict(current - 1);
        break;
      case "resolve":
        save();
        break;
    }
  }

  const SOURCE: Record<Pick["kind"], string> = { yours: "yours", theirs: "theirs", both: "both", edited: "edited" };
</script>

<svelte:window onkeydown={onKeydown} />

{#snippet lines(list: string[], first: number | null, tone = "")}
  {#each list as line, i (i)}
    <div class="ln {tone}"><span class="no">{first === null ? "" : first + i}</span><code>{#if line.length > LONG_TEXT}<LongText text={line} />{:else}{line || " "}{/if}</code></div>
  {/each}
{/snippet}

{#snippet conflictLines(list: string[], first: number | null, chunk: number)}
  {@const shown = STEP + (opened.get(chunk) ?? 0)}
  {@render lines(list.slice(0, shown), first)}
  {#if list.length > shown}
    {@render foldButton(chunk, list.length - shown, "more")}
  {/if}
{/snippet}

{#snippet foldButton(chunk: number, hidden: number, what: "more" | "unchanged")}
  {@const step = nextStep(chunk)}
  <button class="bare fold" onmousedown={(e) => e.preventDefault()} onclick={() => open(chunk)}
    >⋯ {plural(hidden, `${what} line`)}{hidden > step ? ` · Show ${step.toLocaleString("en-US")}` : ""}</button
  >
{/snippet}

<section class="tm" aria-label="Merge {path}">
  <div class="fbar">
    <FileName {path} />
    <span class="r">{@render tools?.()}</span>
  </div>
  {#if note}
    <div class="flag note" role="status">{note}</div>
  {/if}

  {#if error}
    <p role="alert" class="err">{error}</p>
  {:else if text}
    <div class="hk">
      <span class="pos" title={conflicts.length ? "F7 next · Shift+F7 previous" : undefined}>
        {#if conflicts.length}
          Conflict {current + 1} of {conflicts.length}
        {:else}
          No conflicts remaining. Save to mark as resolved.
        {/if}
      </span>
      <span class="sp"></span>
      {#if conflicts.length}
        <button class:on={picks.get(conflicts[current])?.kind === "yours"} onmousedown={(e) => e.preventDefault()} onclick={() => choose({ kind: "yours" })}
          ><span class="run">Yours <span class="k">Alt+<Icon name="kLeft" /></span></span></button
        >
        <button class:on={picks.get(conflicts[current])?.kind === "theirs"} onmousedown={(e) => e.preventDefault()} onclick={() => choose({ kind: "theirs" })}
          ><span class="run">Theirs <span class="k">Alt+<Icon name="kRight" /></span></span></button
        >
        <button class:on={picks.get(conflicts[current])?.kind === "both"} onmousedown={(e) => e.preventDefault()} onclick={() => choose({ kind: "both" })}
          ><span class="run">Use both, yours first <span class="k">Alt+<Icon name="kDown" /></span></span></button
        >
        <button onmousedown={(e) => e.preventDefault()} onclick={() => startEdit()}><span class="run">Edit <span class="k">E</span></span></button>
      {/if}
    </div>

    <div class="heads">
      <span class="yours">Yours · {yoursLabel}</span>
      <span>Result</span>
      <span class="theirs">Theirs · {theirsLabel}</span>
    </div>
    <div class="grid" bind:this={body}>
      {#each chunkBlocks as block, b (b)}
        {#if chunksShown.drawn.has(b)}
          {#each block as { chunk, i } (i)}
            {#if chunk.kind === "same"}
              {@const fold = foldSame(chunk.lines.length, i > 0, i < text.chunks.length - 1, opened.get(i))}
              {#each [null, starts[i], null] as first, col (col)}
                <div class="cell same">
                  {@render lines(chunk.lines.slice(0, fold.head), first)}
                  {#if fold.hidden}
                    {@render foldButton(i, fold.hidden, "unchanged")}
                    {@render lines(chunk.lines.slice(chunk.lines.length - fold.tail), first === null ? null : first + fold.head + fold.hidden)}
                  {/if}
                </div>
              {/each}
            {:else}
              {@const pos = conflictPos.get(i) ?? -1}
              {@const pick = picks.get(i)}
              <div class="cell side yours" class:cur={pos === current} class:dim={pick && pick.kind === "theirs"} data-conflict={pos}>
                <button class="bare arrow" title="Use yours (Alt+←)" aria-label="Use yours" onmousedown={(e) => e.preventDefault()} onclick={() => choose({ kind: "yours" }, pos)}><Icon name="kRight" /></button>
                {@render conflictLines(chunk.yours, null, i)}
                {#if chunk.yours.length === 0}<div class="gone">deleted these lines</div>{/if}
              </div>
              <div class="cell res" class:cur={pos === current} class:open={!pick}>
                {#if editing?.chunk === i}
                  <textarea
                    aria-label="Edit result"
                    rows={Math.max(2, editing.value.split("\n").length)}
                    bind:value={editing.value}
                    onkeydown={onEditKey}
                    onblur={finishEdit}
                  ></textarea>
                  <span class="ab">Ctrl+<Icon name="kEnter" /> done · Esc cancel</span>
                {:else if pick}
                  {@const result = pickLines(chunk, pick)}
                  <div class="from {SOURCE[pick.kind]}">
                    {@render conflictLines(result, starts[i], i)}
                    {#if result.length === 0}<div class="gone">no lines</div>{/if}
                  </div>
                {:else}
                  <div class="pending">
                    Pick a side, or <button class="bare link" onclick={() => choose({ kind: "both" }, pos)}>use both</button>
                  </div>
                {/if}
              </div>
              <div class="cell side theirs" class:cur={pos === current} class:dim={pick && pick.kind === "yours"}>
                <button class="bare arrow" title="Use theirs (Alt+→)" aria-label="Use theirs" onmousedown={(e) => e.preventDefault()} onclick={() => choose({ kind: "theirs" }, pos)}><Icon name="kLeft" /></button>
                {@render conflictLines(chunk.theirs, null, i)}
                {#if chunk.theirs.length === 0}<div class="gone">deleted these lines</div>{/if}
              </div>
            {/if}
          {/each}
        {:else}
          <div class="spacer" style="grid-column: 1 / -1; height: {block.length * 44}px" aria-hidden="true" use:chunksShown.spacer={b}></div>
        {/if}
      {/each}
    </div>

    <div class="sum">
      <span class="ab">{picked} of {conflicts.length} resolved</span>
      <span class="sp"></span>
      <button class="pri" disabled={!complete || busy} onclick={save}><span class="run">Save and mark resolved <span class="k">Ctrl+<Icon name="kEnter" /></span></span></button>
    </div>
  {:else}
    <p class="ab loading">Loading…</p>
  {/if}
</section>

<style>
  .tm {
    display: flex;
    flex-direction: column;
    min-height: 0;
    height: 100%;
    background: var(--panel);
  }
  .note {
    margin: 6px 10px 0;
    flex: none;
  }
  .err,
  .loading {
    padding: 10px;
    margin: 0;
  }
  .hk {
    display: flex;
    align-items: center;
    gap: 6px;
    min-height: 34px;
    padding: 4px 10px;
    background: var(--hover);
    border-bottom: 1px solid var(--line);
    flex: none;
    flex-wrap: wrap;
  }
  .pos {
    font: 11.5px var(--mono);
    color: var(--muted);
  }
  .heads,
  .grid {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
  }
  .heads {
    flex: none;
    border-bottom: 1px solid var(--line);
    background: var(--bg);
    font: 600 11.5px var(--body);
  }
  .heads span {
    padding: 5px 10px;
    border-right: 1px solid var(--line);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .heads .yours {
    color: var(--yours);
  }
  .heads .theirs {
    color: var(--theirs);
  }
  .grid {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    align-content: start;
    font: 12px/18px var(--mono);
  }
  .cell {
    border-right: 1px solid var(--line);
    min-width: 0;
    position: relative;
  }
  .cell.same {
    color: var(--muted);
  }
  .ln {
    display: grid;
    grid-template-columns: 38px minmax(0, 1fr);
  }
  .no {
    color: var(--muted);
    opacity: 0.7;
    text-align: right;
    padding-right: 8px;
    user-select: none;
  }
  .ln code {
    font: inherit;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .side,
  .res {
    border-block: 1px solid var(--line);
    padding: 2px 0;
  }
  .side.yours {
    background: var(--yours-bg);
    color: var(--fg);
  }
  .side.theirs {
    background: var(--theirs-bg);
    color: var(--fg);
  }
  .side.dim {
    opacity: 0.45;
  }
  .cur {
    box-shadow: inset 0 2px 0 var(--l0), inset 0 -2px 0 var(--l0);
  }
  .res.open {
    background: var(--bad);
  }
  .from.yours {
    background: var(--yours-bg);
  }
  .from.theirs {
    background: var(--theirs-bg);
  }
  .from.both {
    background: linear-gradient(90deg, var(--yours-bg), var(--theirs-bg));
  }
  .from.edited {
    background: var(--add);
  }
  /* Sits in the empty line-number gutter of the yours / theirs columns. */
  .arrow {
    border: 0;
    padding: 0;
    position: absolute;
    top: 2px;
    left: 6px;
    width: 26px;
    height: 18px;
    text-align: center;
    border-radius: 4px;
    font: 600 13px var(--body);
    color: var(--yours);
    background: var(--panel);
    cursor: default;
  }
  .theirs .arrow {
    color: var(--theirs);
  }
  .arrow:hover {
    background: var(--sel);
  }
  .pending {
    padding: 0 10px;
    color: var(--bad-ink);
    font: 11.5px/18px var(--body);
  }
  .link {
    text-decoration: underline;
    color: inherit;
  }
  .gone {
    padding-left: 38px;
    color: var(--muted);
    font: italic 11px var(--body);
  }
  .fold {
    border: 0;
    padding: 0;
    height: auto;
    border-radius: 0;
    display: block;
    width: 100%;
    text-align: center;
    color: var(--muted);
    font: 11px var(--body);
    background: var(--bg);
    border-block: 1px dashed var(--line);
    cursor: default;
  }
  .fold:hover {
    color: var(--fg);
  }
  textarea {
    display: block;
    width: calc(100% - 8px);
    margin: 2px 4px;
    font: 12px/18px var(--mono);
    resize: vertical;
    background: var(--panel);
  }
  .res .ab {
    padding: 0 6px;
  }
  .sum {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 10px;
    border-top: 1px solid var(--line);
    flex: none;
  }
</style>
