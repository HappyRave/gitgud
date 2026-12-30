<script lang="ts">
  import { tick, type Snippet } from "svelte";
  import type { MergeRow, PropertyMerge, RowPick } from "$lib/api";
  import { inTextField } from "$lib/keys";
  import { HeldPicks, type PropertyPicks } from "$lib/merge/heldPicks";
  import { type Filter, resultText, toPicks } from "$lib/merge/property";
  import { PropertyTable } from "$lib/merge/propertyTable.svelte";
  import { getRepoProgress } from "$lib/repo/activity";
  import { plural } from "$lib/text";
  import FileName from "$lib/components/chrome/FileName.svelte";
  import Icon from "$lib/components/chrome/Icon.svelte";
  import MergeResultPane from "./MergeResultPane.svelte";

  let {
    repoId,
    path,
    revision,
    yoursLabel,
    theirsLabel,
    busy = false,
    suspended = false,
    held = new HeldPicks(),
    onresolve,
    tools,
    onback,
    onfallbacktext,
  }: {
    repoId: number;
    path: string;
    revision: number;
    yoursLabel: string;
    theirsLabel: string;
    busy?: boolean;
    suspended?: boolean;
    /** The file's picks, kept by the parent while another file shows. */
    held?: PropertyPicks;
    onresolve: (picks: RowPick[]) => void;
    /** More controls for the file's bar. */
    tools?: Snippet;
    /** LFS files: back to picking a side. */
    onback?: () => void;
    /** The file can't be merged by property: fall back to another resolver. */
    onfallbacktext: (reason: string) => void;
  } = $props();

  const table = new PropertyTable(
    {
      get repoId() {
        return repoId;
      },
      get path() {
        return path;
      },
      get held() {
        return held;
      },
    },
    getRepoProgress().activity,
  );
  const merge = $derived(table.merge);
  const clashes = $derived(table.clashes);
  const oneSided = $derived(table.oneSided);
  const left = $derived(table.left);
  const kept = $derived(table.kept);
  const check = $derived(table.check);
  const showResult = $derived(table.has3d && table.resultOpen);
  let resultEl = $state<HTMLElement | null>(null);
  let editInput = $state<HTMLInputElement | null>(null);

  /** Below this width the base moves into the property's line. */
  const NARROW = 620;
  let width = $state(0);
  const narrow = $derived(width > 0 && width < NARROW);
  const columns = $derived(narrow ? 4 : 5);

  $effect(() => {
    void revision;
    return table.load((err) => onfallbacktext(String(err)));
  });
  $effect(() => table.checkResult());

  function startEdit(row: MergeRow) {
    table.startEdit(row);
    tick().then(() => editInput?.focus());
  }

  function save() {
    if (merge && left === 0 && !busy) {
      onresolve(toPicks(merge.rows, table.picks));
    }
  }

  function onKeydown(event: KeyboardEvent) {
    if (
      suspended ||
      table.editing ||
      event.altKey ||
      event.metaKey ||
      inTextField(event.target) ||
      (event.target instanceof Node && resultEl?.contains(event.target))
    ) {
      return;
    }
    if (event.ctrlKey) {
      if (event.key === "Enter") {
        event.preventDefault();
        save();
      }
      return;
    }
    if ((event.key === "r" || event.key === "R") && table.resultOpen && !table.draft.building) {
      event.preventDefault();
      table.build();
      return;
    }
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      const at = table.move(event.key === "ArrowDown" ? 1 : -1);
      document.getElementById(`pm-${uid}-${at}`)?.scrollIntoView({ block: "nearest" });
      return;
    }
    const { current } = table;
    if (!current) {
      return;
    }
    if (event.key === "1" || event.key === "2") {
      event.preventDefault();
      table.choose(current, event.key === "1" ? "yours" : "theirs");
    } else if ((event.key === "e" || event.key === "E") && current.editable) {
      event.preventDefault();
      startEdit(current);
    }
  }

  const FILTERS: { id: Filter; label: string; count: (m: PropertyMerge) => number }[] = [
    { id: "all", label: "All", count: (m) => m.rows.length },
    { id: "clashes", label: "Clashes", count: (m) => m.clashes },
    { id: "yours", label: "Yours", count: (m) => m.yours },
    { id: "theirs", label: "Theirs", count: (m) => m.theirs },
    { id: "objects", label: "Objects added / deleted", count: (m) => m.objects },
  ];

  const uid = $props.id();
  const sideName = (side: "yours" | "theirs") => (side === "yours" ? yoursLabel : theirsLabel);
</script>

<svelte:window onkeydown={onKeydown} />

{#snippet valueCell(row: MergeRow, side: "yours" | "theirs")}
  {@const text = side === "yours" ? row.yours : row.theirs}
  {@const choice = table.choiceOf(row)}
  {@const chosen = choice === side}
  {@const unchanged = row.source !== "clash" && row.source !== side}
  <button
    type="button"
    class="v {side}"
    class:choice={row.source === "clash"}
    class:chosen
    class:settled={row.source === "clash" && choice !== null}
    class:same={unchanged && !chosen}
    title={text ?? "absent"}
    aria-label="{sideName(side)}: {text ?? 'absent'}"
    onclick={(e) => {
      e.stopPropagation();
      table.choose(row, side);
    }}
    >{#if row.source === "clash"}<span class="val">{text ?? "—"}</span><span class="k">{side === "yours" ? 1 : 2}</span>{:else}{text ?? "—"}{/if}</button
  >
{/snippet}

{#snippet tableRow(row: MergeRow)}
  {@const choice = table.choiceOf(row)}
  {@const result = resultText(row, choice)}
  {@const active = row.id === table.currentId}
  <tr id="pm-{uid}-{row.id}" class:clash={row.source === "clash"} class:active onclick={() => (table.currentId = row.id)}>
    <td class="prop">
      <div class="obj">{row.objectPath}{#if row.component}<span class="comp">{" › "}{row.component}</span>{/if}</div>
      <div class="pname mono">{row.property}{#if narrow}{" "}<span class="was" title={row.base ?? "absent"}>· was {row.base ?? "absent"}</span>{/if}</div>
    </td>
    {#if !narrow}
      <td><span class="v base" title={row.base ?? "absent"}>{row.base ?? "—"}</span></td>
    {/if}
    <td>{@render valueCell(row, "yours")}</td>
    <td>{@render valueCell(row, "theirs")}</td>
    <td class="res">
      {#if table.editing?.id === row.id}
        <span class="editrow">
          <input
            bind:this={editInput}
            type="text"
            aria-label="Edit {row.property}"
            bind:value={table.editing.value}
            onkeydown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                table.commitEdit();
              } else if (e.key === "Escape") {
                e.preventDefault();
                table.editing = null;
              }
            }}
            onblur={() => table.leaveEdit()}
          />
          <button type="button" class="sm" onmousedown={(e) => e.preventDefault()} onclick={() => table.commitEdit()}>Set</button>
        </span>
      {:else if result === null}
        <span class="v need">{narrow ? "pick" : `pick 1 · 2${row.editable ? " · E" : ""}`}</span>
      {:else}
        <div class="made">
          <span class="v out" title={result}>{result}</span>
          {#if typeof choice === "object"}
            <span class="chip edited">edited</span>
          {:else if choice}
            <span class="chip {choice}">{choice}</span>
          {/if}
          {#if row.editable}
            <button
              type="button"
              class="edit"
              aria-label="Edit {row.property}"
              title="Edit (E)"
              onclick={(e) => {
                e.stopPropagation();
                startEdit(row);
              }}>E</button
            >
          {/if}
        </div>
      {/if}
    </td>
  </tr>
  {#if active && (row.kind === "order" || row.yoursDetail.length > 0 || row.theirsDetail.length > 0)}
    <tr class="detail">
      <td colspan={columns}>
        {#if row.kind === "order"}
          <p class="dh">Both of you added items here. Both are kept; which comes first?</p>
        {/if}
        <div class="sides">
          {#each ["yours", "theirs"] as const as side (side)}
            {@const lines = side === "yours" ? row.yoursDetail : row.theirsDetail}
            {#if lines.length > 0}
              <button type="button" class="card {side}" class:chosen={choice === side} onclick={() => table.choose(row, side)}>
                <b>
                  {#if row.kind === "order"}
                    {side === "yours" ? "Yours" : "Theirs"} first
                  {:else}
                    {sideName(side)}'s changes to it
                  {/if}
                  <span class="k">{side === "yours" ? 1 : 2}</span>
                </b>
                {#each lines as line, i (i)}
                  <span class="mono">{line}</span>
                {/each}
              </button>
            {/if}
          {/each}
        </div>
      </td>
    </tr>
  {/if}
{/snippet}

<section class="umt" aria-label="Merge by property for {path}">
  <div class="fbar wrap">
    <FileName {path} />
    {#if table.totalClashes > 0}
      <span>· {left === 0 ? "every clash picked" : `${left} ${left === 1 ? "clash" : "clashes"} left`}</span>
    {/if}
    <span class="r">
      {@render tools?.()}
      {#if table.totalClashes > 0}
        <button type="button" class="sm" title="Pick {yoursLabel} for every clash" onclick={() => table.pickAll("yours")}>All yours</button>
        <button type="button" class="sm" title="Pick {theirsLabel} for every clash" onclick={() => table.pickAll("theirs")}>All theirs</button>
      {/if}
      {#if onback}
        <button type="button" class="sm" onclick={onback}>Pick a side instead</button>
      {/if}
      {#if table.has3d}
        <button type="button" class="sm" class:on={showResult} disabled={!merge} aria-pressed={showResult} onclick={() => table.toggleResult()}
          >Result in 3D</button
        >
      {/if}
      <button type="button" class="pri sm" disabled={!merge || left > 0 || busy} onclick={save}>Save and mark resolved</button>
    </span>
  </div>

  {#if !merge}
    <p class="note">Reading the three versions…</p>
  {:else}
    <div class="body" class:split={showResult}>
      <div class="left" class:narrow bind:clientWidth={width}>
        <div class="pills" role="group" aria-label="Show">
          {#each FILTERS as f (f.id)}
            {@const on = table.filter === f.id}
            <button type="button" class="chip sm" class:on aria-pressed={on} onclick={() => (table.filter = f.id)}>
              {f.label} <span class="n">{f.count(merge)}</span>
            </button>
          {/each}
        </div>
        <div class="scroll">
          {#if merge.rows.length === 0}
            <p class="note">Both sides made the same changes: save to take them.</p>
          {:else}
            <table class="tbl" aria-label="Changes">
              <thead>
                <tr>
                  <th class="col-prop cut">{narrow ? "Property" : "Object › Component › Property"}</th>
                  {#if !narrow}<th class="col-base">Base</th>{/if}
                  <th class="col-yours cut" title={yoursLabel}>{narrow ? "Yours" : yoursLabel} <span class="k">1</span></th>
                  <th class="col-theirs cut" title={theirsLabel}>{narrow ? "Theirs" : theirsLabel} <span class="k">2</span></th>
                  <th>Result <span class="k">E</span></th>
                </tr>
              </thead>
              <tbody>
                {#if clashes.length > 0}
                  <tr class="grp-row"><td colspan={columns}>Clashes · {left} to pick</td></tr>
                  {#each clashes as row (row.id)}
                    {@render tableRow(row)}
                  {/each}
                  {#if table.clashesHidden > 0}
                    <tr class="more">
                      <td colspan={columns}>
                        {table.clashesHidden} more clashes
                        <button type="button" class="sm" onclick={() => table.showMoreClashes()}>Show more</button>
                      </td>
                    </tr>
                  {/if}
                {/if}
                {#if oneSided.length > 0}
                  <tr class="grp-row"><td colspan={columns}>Changed on one side · applied · {table.oneSidedCount}</td></tr>
                  {#each oneSided as row (row.id)}
                    {@render tableRow(row)}
                  {/each}
                  {#if oneSided.length < table.oneSidedCount}
                    <tr class="more">
                      <td colspan={columns}>
                        {table.oneSidedCount - oneSided.length} more
                        <button type="button" class="sm" onclick={() => table.showAll()}>Show all</button>
                      </td>
                    </tr>
                  {/if}
                {/if}
              </tbody>
            </table>
          {/if}

          {#if left === 0}
            <section class="summary" aria-label="Merge summary">
              <b>The result keeps {plural(kept.yours, "change")} from {yoursLabel}, {kept.theirs} from {theirsLabel}{kept.edited ? `, ${kept.edited} edited` : ""}.</b>
              {#if table.checkError}
                <span class="bad">{table.checkError}</span>
              {:else if !check}
                <span class="muted">Checking the result…</span>
              {:else if check.issues.length === 0}
                <span class="ok"><Icon name="check" /> No broken references or duplicate fileIDs</span>
              {:else}
                <span class="bad"><Icon name="warning" /> {plural(check.issues.length, "issue")} in the result:</span>
                <ul>
                  {#each check.issues as issue, i (i)}
                    <li>{issue.detail}</li>
                  {/each}
                </ul>
              {/if}
              <span class="muted">Saving writes the file and stages it{onback ? "; git stores it in LFS again" : ""}. Ctrl+Z undoes it.</span>
            </section>
          {/if}
        </div>
      </div>
      {#if showResult}
        <MergeResultPane
          {repoId}
          {path}
          draft={table.draft}
          rows={merge.rows}
          since={table.since}
          {yoursLabel}
          {theirsLabel}
          onbuild={() => table.build()}
          bind:el={resultEl}
        />
      {/if}
    </div>
  {/if}
</section>

<style>
  .umt {
    display: flex;
    flex-direction: column;
    min-height: 0;
    height: 100%;
  }
  .fbar.wrap {
    flex-wrap: wrap;
    padding-block: 3px;
  }
  .fbar.wrap .r {
    flex-wrap: wrap;
    flex-shrink: 1;
  }
  .pills {
    display: flex;
    gap: 5px;
    padding: 6px 10px;
    border-bottom: 1px solid var(--line);
    flex-wrap: wrap;
  }
  .chip .n {
    font: 10.5px var(--mono);
    margin-left: 3px;
  }
  .scroll {
    flex: 1;
    overflow: auto;
    padding: 0 0 10px;
  }
  .body {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: minmax(0, 1fr);
  }
  .body.split {
    grid-template-columns: minmax(0, 1.4fr) minmax(320px, 1fr);
  }
  .left {
    display: flex;
    flex-direction: column;
    min-height: 0;
    min-width: 0;
  }
  .tbl {
    width: 100%;
    table-layout: fixed;
    border-collapse: collapse;
    font-size: 11.5px;
  }
  .col-prop {
    width: 23%;
  }
  .col-base {
    width: 14%;
  }
  .col-yours,
  .col-theirs {
    width: 21%;
  }
  .narrow .col-prop {
    width: 35%;
  }
  .tbl th {
    position: sticky;
    top: 0;
    z-index: var(--z-sticky);
    background: var(--panel);
    text-align: left;
    padding: 5px 8px;
    font-weight: 600;
    color: var(--muted);
    border-bottom: 1px solid var(--line);
    white-space: nowrap;
  }
  .tbl td {
    padding: 4px 8px;
    border-bottom: 1px solid var(--line);
    vertical-align: middle;
  }
  .tbl tr.active td {
    background: var(--hover);
  }
  .tbl tr.clash td:first-child {
    box-shadow: inset 3px 0 var(--bad-ink);
  }
  .grp-row td {
    background: var(--bg);
    font: 600 10px var(--mono);
    letter-spacing: 0.05em;
    text-transform: uppercase;
    color: var(--muted);
  }
  .tbl th.col-yours {
    color: var(--yours);
  }
  .tbl th.col-theirs {
    color: var(--theirs);
  }
  .obj {
    font-weight: 600;
    overflow-wrap: anywhere;
  }
  .comp {
    font-weight: 400;
    color: var(--muted);
  }
  .pname {
    color: var(--muted);
    font-size: 11px;
    overflow-wrap: anywhere;
  }
  .was {
    opacity: 0.8;
  }
  .v {
    display: inline-block;
    box-sizing: border-box;
    max-width: calc(100% + 7px);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    vertical-align: middle;
    font: 11.5px var(--mono);
    padding: 1px 6px;
    /* The text keeps the column's edge; the box of a picked one hangs out. */
    margin-left: -7px;
    border-radius: 3px;
    border: 1px solid transparent;
    background: none;
    text-align: left;
  }
  .v.base,
  .v.same {
    color: var(--muted);
  }
  .v.same {
    opacity: 0.6;
  }
  button.v {
    cursor: default;
    height: auto;
  }
  /* As tall as the plain values beside them, not trimmed as a button's label is. */
  button.v,
  button.v > * {
    text-box: normal;
  }
  button.v:hover:not(.choice) {
    border-color: var(--line);
  }
  button.v.choice:hover:not(.chosen) {
    border-color: currentColor;
    background: var(--hover);
  }
  .v.yours {
    color: var(--yours);
  }
  .v.theirs {
    color: var(--theirs);
  }
  /* Boxed: something to pick. A value already applied is plain, though clicking it still takes it. */
  .v.choice {
    display: inline-flex;
    justify-content: space-between;
    align-items: baseline;
    gap: 10px;
    min-width: 64px;
    border-color: currentColor;
    background: var(--panel);
  }
  .v.choice .val {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .v.choice.settled:not(.chosen) {
    border-color: var(--line);
  }
  .v.choice.yours.chosen {
    background: var(--yours-bg);
  }
  .v.choice.theirs.chosen {
    background: var(--theirs-bg);
  }
  .v.need {
    color: var(--bad-ink);
    border: 1px dashed var(--bad-ink);
  }
  .res {
    white-space: nowrap;
  }
  .made {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 54px 24px;
    align-items: center;
  }
  .made .v {
    justify-self: start;
  }
  .made .edit {
    grid-column: 3;
    justify-self: end;
  }
  /* The picked value is boxed beside it, so the chip can go; E shows on the row you're on. */
  .narrow .made {
    grid-template-columns: minmax(0, 1fr) auto;
  }
  .narrow .made .chip,
  .narrow tr:not(.active, :hover) .edit,
  .narrow .editrow button {
    display: none;
  }
  .narrow .made .edit {
    grid-column: 2;
  }
  .narrow .v.choice {
    min-width: 0;
    gap: 5px;
  }
  span.chip {
    justify-self: start;
    display: inline-flex;
    align-items: center;
    height: 13px;
    font: 600 10px var(--mono);
    padding: 0 5px;
    border-radius: 8px;
    margin-left: 4px;
    vertical-align: middle;
  }
  .chip.yours {
    background: var(--yours-bg);
    color: var(--yours);
  }
  .chip.theirs {
    background: var(--theirs-bg);
    color: var(--theirs);
  }
  .chip.edited {
    background: var(--hover);
    color: var(--fg);
  }
  .edit {
    height: 18px;
    padding: 0 5px;
    margin-left: 4px;
    font: 10px var(--mono);
    color: var(--muted);
  }
  .editrow {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .editrow input {
    flex: 1;
    min-width: 0;
    height: 22px;
    font: 11px var(--mono);
  }
  .detail td {
    background: var(--hover);
  }
  .dh {
    margin: 2px 0 6px;
    font-weight: 600;
  }
  .sides {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 8px;
  }
  .card {
    display: grid;
    gap: 2px;
    text-align: left;
    padding: 6px 9px;
    border: 1px solid var(--line);
    border-radius: 5px;
    background: var(--panel);
    height: auto;
    cursor: default;
  }
  .card.yours {
    border-top: 2px solid var(--yours);
  }
  .card.theirs {
    border-top: 2px solid var(--theirs);
  }
  .card.chosen.yours {
    background: var(--yours-bg);
  }
  .card.chosen.theirs {
    background: var(--theirs-bg);
  }
  .more td {
    color: var(--muted);
  }
  .summary {
    display: grid;
    gap: 4px;
    margin: 12px 10px 0;
    padding: 10px 12px;
    border: 1px solid var(--line);
    border-radius: 6px;
    background: var(--panel);
    font-size: 12px;
  }
  .summary ul {
    margin: 0;
    padding-left: 18px;
  }
  .note {
    margin: 10px;
    color: var(--muted);
  }
</style>
