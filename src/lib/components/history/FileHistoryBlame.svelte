<script lang="ts">
  import { tick, untrack } from "svelte";
  import { blameFile, commitFileDiff, commitUnityDiff, fileHistory, type BlameLine, type FileCommit } from "$lib/api";
  import { detectLanguage, highlightLine } from "$lib/diff/highlight";
  import { blocks, DrawnBlocks } from "$lib/drawnBlocks.svelte";
  import { clampList, commitListsHeight, SPLIT_PX } from "$lib/inspector";
  import { setPaneSize } from "$lib/prefs.svelte";
  import { age, fullDate } from "$lib/time";
  import { getRepoProgress } from "$lib/repo/activity";
  import ChangeBadge from "$lib/components/chrome/ChangeBadge.svelte";
  import FileDiffPane from "$lib/components/working/FileDiffPane.svelte";
  import Icon from "$lib/components/chrome/Icon.svelte";
  import Splitter from "$lib/components/chrome/Splitter.svelte";

  let {
    repoId,
    path,
    initialMode = "history",
    rev = null,
    from = null,
    onselectcommit,
    onclose,
  }: {
    repoId: number;
    path: string;
    initialMode?: "history" | "blame";
    rev?: string | null;
    /** The commit it was opened from: its version shows first. */
    from?: string | null;
    onselectcommit?: (commitId: string) => void;
    onclose: () => void;
  } = $props();

  const CHANGE_BADGE: Record<string, string> = {
    added: "A",
    modified: "M",
    deleted: "D",
    renamed: "R",
    typeChange: "T",
  };

  const lang = $derived(detectLanguage(path));
  let mode = $state<"history" | "blame">("history");
  let history = $state.raw<FileCommit[] | null>(null);
  /** The version whose changes show under the list. */
  let at = $state(0);
  const shown = $derived(history?.[at] ?? null);
  let blame = $state.raw<BlameLine[] | null>(null);
  /** Blame rows drawn as they near the view: a long file has tens of thousands. */
  const BLOCK = 200;
  const blameBlocks = $derived(blame ? blocks(blame, BLOCK) : []);
  const linesShown = new DrawnBlocks();
  let blameEl = $state<HTMLElement | null>(null);
  const histBlocks = $derived(history ? blocks(history, BLOCK) : []);
  const histShown = new DrawnBlocks();
  let histEl = $state<HTMLElement | null>(null);
  $effect(() => {
    void blame;
    untrack(() => linesShown.reset());
  });
  $effect(() => {
    void history;
    untrack(() => histShown.reset());
  });
  $effect(() => {
    if (blameEl) {
      return linesShown.watch(blameEl);
    }
  });
  $effect(() => {
    if (histEl) {
      return histShown.watch(histEl);
    }
  });
  let error = $state<string | null>(null);
  const repoProgress = getRepoProgress();

  let lastInit = "";
  $effect(() => {
    const key = `${path}:${initialMode}:${rev ?? ""}`;
    if (key !== lastInit) {
      lastInit = key;
      mode = initialMode;
    }
  });

  $effect(() => {
    const id = repoId;
    const p = path;
    const m = mode;
    const r = rev;
    let stale = false;
    error = null;

    if (m === "history") {
      history = null;
      repoProgress.activity("Loading file history…", () => fileHistory(id, p)).then(
        (items) => {
          if (!stale) {
            history = items;
            at = Math.max(0, items.findIndex((c) => c.id === untrack(() => from)));
            void tick().then(() => {
              reveal();
              // Up / Down walk the versions at once, unless something else has the focus.
              if (document.activeElement === document.body) {
                histEl?.focus({ preventScroll: true });
              }
            });
          }
        },
        (err) => {
          if (!stale) {
            error = String(err);
          }
        },
      );
    } else {
      blame = null;
      repoProgress.activity("Loading file blame…", () => blameFile(id, p, r)).then(
        (lines) => {
          if (!stale) {
            blame = lines;
          }
        },
        (err) => {
          if (!stale) {
            error = String(err);
          }
        },
      );
    }

    return () => {
      stale = true;
    };
  });

  const ROW_PX = 24;

  function reveal() {
    const top = at * ROW_PX;
    if (histEl && (top < histEl.scrollTop || top + ROW_PX * 2 > histEl.scrollTop + histEl.clientHeight)) {
      histEl.scrollTop = top - histEl.clientHeight / 2;
    }
  }

  function walk(event: KeyboardEvent) {
    const step = event.key === "ArrowDown" ? 1 : event.key === "ArrowUp" ? -1 : 0;
    if (!step || !history) {
      return;
    }
    event.preventDefault();
    at = Math.max(0, Math.min(history.length - 1, at + step));
    reveal();
  }

  let el = $state<HTMLElement | null>(null);
  let dragStart = 0;
  /** Header, splitter, the version's line and the smallest diff. */
  const REST_PX = 28 + SPLIT_PX + 34 + 120;
  const listHeight = () => histEl?.offsetHeight ?? commitListsHeight();

  function resizeList(h: number) {
    setPaneSize("commitListsHeight", clampList(h, el?.clientHeight || 800, REST_PX));
  }

  function laneVar(commit: string): string {
    let sum = 0;
    for (let i = 0; i < Math.min(commit.length, 8); i++) {
      sum += commit.charCodeAt(i);
    }
    return `var(--l${sum % 5})`;
  }
</script>

<section class="fhb" bind:this={el} aria-label="File history and blame for {path}">
  <div class="ph">
    <span class="title mono" title={path}>{path}</span>
    <span class="r actions">
      <button
        type="button"
        class="xs"
        class:on={mode === "history"}
        aria-pressed={mode === "history"}
        onclick={() => (mode = "history")}>History</button
      >
      <button
        type="button"
        class="xs"
        class:on={mode === "blame"}
        aria-pressed={mode === "blame"}
        onclick={() => (mode = "blame")}>Blame</button
      >
      <button type="button" class="xs" aria-label="Close file inspector" onclick={onclose}><Icon name="close" /> <span>Close</span></button>
    </span>
  </div>

  {#if error}
    <p class="err" role="alert">{error}</p>
  {:else if mode === "history"}
    {#if history === null}
      <p class="note">Loading history…</p>
    {:else if history.length === 0}
      <p class="note">No commits recorded for this file.</p>
    {:else}
      <!-- svelte-ignore a11y_no_noninteractive_tabindex (Up / Down walk its versions) -->
      <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
      <div class="versions" style:--h="{commitListsHeight()}px" role="group" aria-label="Versions" tabindex="0" bind:this={histEl} onkeydown={walk}>
        <ul class="hist" aria-label="File commits">
          {#each histBlocks as block, b (b)}
            {#if histShown.drawn.has(b)}
              {#each block as item, j (item.id)}
                {@const i = b * BLOCK + j}
                <li>
                  <button
                    type="button"
                    class="hrow it"
                    class:sel={i === at}
                    aria-current={i === at}
                    tabindex="-1"
                    onclick={() => (at = i)}
                    ondblclick={() => onselectcommit?.(item.id)}
                  >
                    <ChangeBadge letter={CHANGE_BADGE[item.change] ?? "M"} />
                    <span class="sha mono">{item.shortId}</span>
                    <span class="subj">{item.subject}</span>
                    <span class="meta" title={fullDate(item.time)}>{item.author} · {age(item.time)}</span>
                  </button>
                </li>
              {/each}
            {:else}
              <li class="spacer" aria-hidden="true" style:height="{block.length * ROW_PX}px" use:histShown.spacer={b}></li>
            {/if}
          {/each}
        </ul>
      </div>
      <Splitter
        orientation="horizontal"
        label="Resize the version list"
        onstart={() => (dragStart = listHeight())}
        ondrag={(d) => resizeList(dragStart + d)}
        onstep={(d) => resizeList(listHeight() + d)}
        onreset={() => setPaneSize("commitListsHeight", null)}
      />
      {#if shown}
        {@const { id, change, path: name } = shown}
        <div class="version">
          <b title={shown.subject}>{shown.subject}</b>
          <span class="meta" title={fullDate(shown.time)}>{shown.author} · {age(shown.time)}</span>
          {#if onselectcommit}<button type="button" class="sm" onclick={() => onselectcommit(id)}>Open commit</button>{/if}
        </div>
        <FileDiffPane
          {repoId}
          path={name}
          version={id}
          load={(ws) => commitFileDiff(repoId, id, name, ws)}
          loadUnity={() => commitUnityDiff(repoId, id, name)}
          before={change === "added" || change === "renamed" ? null : { label: "Before", at: { at: "parent", commit: id } }}
          after={{ label: shown.shortId, at: { at: "commit", commit: id } }}
        />
      {/if}
    {/if}
  {:else if blame === null}
    <p class="note">Loading blame…</p>
  {:else if blame.length === 0}
    <p class="note">No blame annotations available.</p>
  {:else}
    {@const lines = blame}
    <div class="scroll" bind:this={blameEl}>
      <table class="btbl" aria-label="Blame lines">
        {#each blameBlocks as block, b (b)}
          {#if linesShown.drawn.has(b)}
            <tbody>
              {#each block as line, j (line.lineNo)}
                {@const i = b * BLOCK + j}
                {@const same = i > 0 && lines[i - 1].commit === line.commit}
                <tr class:block={!same}>
                  <td class="gutter" style:--stripe={laneVar(line.commit)}>
                    {#if !same && /^0+$/.test(line.commit)}
                      <i class="own">Not committed yet</i>
                    {:else if !same}
                      <button
                        type="button"
                        class="bare cbtn"
                        title="{line.shortCommit} · {line.author} · {line.time ? `${fullDate(line.time)} · ` : ''}{line.summary}"
                        onclick={() => onselectcommit?.(line.commit)}
                      >
                        <span class="sha mono">{line.shortCommit}</span>
                        <span class="au">{line.author}</span>
                        <span class="dt">{line.time ? age(line.time) : ""}</span>
                      </button>
                    {/if}
                  </td>
                  <td class="ln mono">{line.lineNo}</td>
                  <td class="code mono">{#each highlightLine(line.text, lang) as tok, t (t)}<span class="tok-{tok.kind}">{tok.text}</span>{/each}</td>
                </tr>
              {/each}
            </tbody>
          {:else}
            <tbody use:linesShown.spacer={b}>
              <tr><td colspan="3" style:height="{block.length * 20}px"></td></tr>
            </tbody>
          {/if}
        {/each}
      </table>
    </div>
  {/if}
</section>

<style>
  .fhb {
    display: flex;
    flex-direction: column;
    min-height: 0;
    height: 100%;
  }
  .title {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    text-transform: none;
    letter-spacing: 0;
  }
  .actions {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    flex: none;
  }
  .mono {
    font-family: var(--mono);
  }
  .scroll {
    flex: 1;
    min-height: 0;
    overflow: auto;
  }
  .versions {
    flex: none;
    max-height: var(--h);
    overflow: auto;
    outline: none;
  }
  .versions:focus-visible .sel {
    box-shadow: inset 2px 0 0 var(--l0);
  }
  .version {
    display: flex;
    align-items: center;
    gap: 8px;
    flex: none;
    padding: 5px 10px;
    border-bottom: 1px solid var(--line);
  }
  .version b {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-weight: 600;
  }
  .version button {
    margin-left: auto;
    flex: none;
  }
  .hist {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .hrow {
    display: grid;
    grid-template-columns: 16px 58px minmax(0, 1fr) auto;
    gap: 8px;
    height: 24px;
    padding: 0 10px;
  }
  .sha {
    font-size: 11px;
    color: var(--l0);
  }
  .subj {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .meta {
    font-size: 11px;
    color: var(--muted);
    white-space: nowrap;
  }
  .btbl {
    width: 100%;
    border-collapse: collapse;
    font-size: 11.5px;
    line-height: 19px;
  }
  .btbl tr.block td {
    border-top: 1px solid var(--line);
  }
  .btbl tr:first-child td {
    border-top: 0;
  }
  .gutter {
    width: 190px;
    max-width: 190px;
    padding: 0 6px;
    border-left: 3px solid var(--stripe);
    vertical-align: top;
    white-space: nowrap;
    overflow: hidden;
  }
  .cbtn {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    max-width: 100%;
    cursor: default;
  }
  .cbtn:hover .sha {
    text-decoration: underline;
  }
  .au {
    overflow: hidden;
    text-overflow: ellipsis;
    color: var(--fg);
  }
  .own {
    color: var(--muted);
  }
  .dt {
    color: var(--muted);
    font-size: 10.5px;
  }
  .ln {
    width: 36px;
    padding: 0 8px 0 4px;
    text-align: right;
    color: var(--muted);
    user-select: none;
    vertical-align: top;
  }
  .code {
    padding: 0 8px;
    white-space: pre;
  }
  .err {
    margin: 8px 10px;
    color: var(--bad-ink);
  }
  .note {
    margin: 10px;
    color: var(--muted);
  }
</style>
