<script lang="ts">
  import { SvelteSet } from "svelte/reactivity";
  import { opLog, type OpEntry } from "$lib/api";
  import { repoTab } from "$lib/repo/context";
  import { formatBytes } from "$lib/text";
  import { clock, dayClock, dayName } from "$lib/time";
  import { whileFresh } from "$lib/whileFresh";
  import Icon from "$lib/components/chrome/Icon.svelte";

  const { session, nav, actions, commands, extras } = repoTab();

  let { onclose }: { onclose?: () => void } = $props();

  const repoId = $derived(session.id);
  /** Changes after every write, so the list reloads. */
  const revision = $derived(session.revision + extras.opLogBump);
  const busy = $derived(session.busy);
  const stats = $derived(extras.opStats);
  const reflog = $derived(extras.reflogEntries);

  let entries = $state.raw<OpEntry[] | null>(null);
  let error = $state<string | null>(null);
  let selectedId = $state<number | null>(null);

  const selected = $derived(entries?.find((e) => e.id === selectedId) ?? null);
  const newest = $derived(entries?.find((e) => !e.undone) ?? null);
  /** Where undo stops: nothing from here down can be undone. */
  const cut = $derived(entries?.find((e) => e.drift) ?? null);
  const unfolded = new SvelteSet<number>();

  /** The entries with the line of outside changes above each, and the day headings between them. */
  const rows = $derived.by(() => {
    let shown = "";
    const heading = (time: number | null) => {
      const day = time === null ? shown : dayName(time);
      return day === shown ? null : (shown = day);
    };
    return (entries ?? []).map((entry) => {
      const { drift } = entry;
      // A pull brings commits older than the action it came after: their time would read backwards.
      const since = drift && drift.time !== null && drift.time >= entry.time ? drift.time : null;
      return { entry, drift, since, sinceDay: drift && heading(since), day: heading(entry.time) };
    });
  });

  const canRestoreFiles = (e: OpEntry) => e.paths.length > 0 && (e.reachable || !e.movedHead);

  $effect(() => {
    void revision;
    if (repoId === null) {
      return;
    }
    return whileFresh(
      opLog(repoId),
      (list) => {
        entries = list;
        error = null;
      },
      (err) => (error = String(err)),
    );
  });
</script>

<section class="oplog" aria-label="Op log">
  <h2 class="ph">
    Op log <span class="ct">· every action, discards included</span>
    <span class="r">
      <span>Ctrl+3</span>
      {#if onclose}
        <button type="button" class="xs" onclick={onclose} aria-label="Back to working copy" title="Back to working copy (Esc)"
          ><Icon name="close" /> <span>Close</span></button
        >
      {/if}
    </span>
  </h2>

  {#if error}
    <p role="alert">{error}</p>
  {:else if entries && entries.length === 0}
    <p class="note">Nothing yet. Every stage, commit and discard lands here, and Ctrl+Z undoes it.</p>
  {:else if entries}
    <ul aria-label="Actions">
      {#each rows as { entry, drift, since, sinceDay, day } (entry.id)}
        {#if sinceDay}
          <li class="day" role="presentation">{sinceDay}</li>
        {/if}
        {#if drift}
          {@const open = unfolded.has(entry.id)}
          <li class="outside">
            <button
              class="it line"
              aria-expanded={drift.changes.length > 0 ? open : undefined}
              disabled={drift.changes.length === 0}
              title={drift.reason}
              onclick={() => (open ? unfolded.delete(entry.id) : unfolded.add(entry.id))}
            >
              {#if drift.changes.length > 0}<Icon name={open ? "chevronDown" : "chevronRight"} />{/if}
              <b class="cut">{drift.title}</b>
              {#if since !== null}<span class="tm">{clock(since)}</span>{/if}
              {#if entry === cut}<span>undo stops here</span>{/if}
            </button>
            {#if open}
              <ul class="changes" aria-label={drift.title}>
                {#each drift.changes as change, i (i)}
                  <li>
                    <span class="mono">{change.label}</span>
                    <span class="cut" title={change.text}>{change.text}</span>
                  </li>
                {/each}
                {#if drift.more > 0}
                  <li><span></span><span>and {drift.more} more{drift.changes[0].commit ? ", in the history" : ""}</span></li>
                {/if}
              </ul>
            {/if}
          </li>
        {/if}
        {#if day}
          <li class="day" role="presentation">{day}</li>
        {/if}
        <li class:undone={entry.undone} class:dead={!entry.reachable} class:selected={entry.id === selectedId}>
          <button class="row" aria-pressed={entry.id === selectedId} onclick={() => (selectedId = entry.id)}>
            <span class="tm">{clock(entry.time)}</span>
            <span class="t">{entry.action}</span>
          </button>
          {#if entry.undone}
            <span class="state">undone</span>
          {:else if !entry.reachable}
            {#if canRestoreFiles(entry)}
              <button class="lk" disabled={busy} onclick={() => actions.restoreEntryFiles(entry)}>Restore files</button>
            {/if}
          {:else if entry.id === newest?.id}
            <button class="lk" disabled={busy} onclick={commands.runUndo}>Undo</button>
          {:else}
            <button class="lk" disabled={busy} onclick={() => actions.restoreToEntry(entry)}>Restore</button>
          {/if}
        </li>
      {/each}
    </ul>

    {#if selected}
      <div class="card" aria-label="Entry {dayClock(selected.time)}">
        <b>{dayClock(selected.time)} · {selected.action}</b>
        {#if selected.paths.length > 0}
          <p class="ab">Snapshot before: {selected.paths.join(", ")}</p>
        {/if}
        {#if !selected.undone}
          {#if !selected.reachable}
            <p class="ab">Can't be undone. {cut?.drift?.reason}</p>
          {/if}
          <div class="buttons">
            {#if canRestoreFiles(selected)}
              <button class="pri" disabled={busy} onclick={() => actions.restoreEntryFiles(selected)}>Restore these files</button>
            {/if}
            {#if selected.reachable}
              <button disabled={busy} onclick={() => actions.restoreToEntry(selected)}>Restore whole repo to {dayClock(selected.time)}</button>
            {/if}
          </div>
        {/if}
      </div>
    {/if}
  {/if}

  {#if stats}
    <div class="statsbar" aria-label="Op log storage">
      <span>{stats.entryCount} {stats.entryCount === 1 ? "entry" : "entries"} · {formatBytes(stats.totalBytes)}</span>
      {#if stats.prunableCount > 0}
        <button type="button" class="lk" disabled={busy} onclick={actions.pruneOpLog}>
          Prune old ({stats.prunableCount} · {formatBytes(stats.reclaimableBytes)})
        </button>
      {/if}
    </div>
  {/if}

  {#if reflog.length > 0}
    <details class="reflog">
      <summary>Outside gitgud (reflog) <span class="ct">· {reflog.length}</span></summary>
      <ul class="reflist" aria-label="Git reflog">
        {#each reflog as r, i (i)}
          <li>
            <span class="selid mono" title={r.selector}>{dayClock(r.time)}</span>
            <span class="rsha mono">{r.shortId}</span>
            <span class="cut" title={r.action}>{r.action}</span>
            <button type="button" class="lk" disabled={busy} onclick={() => nav.inspectCommit(r.id)}>Inspect</button>
          </li>
        {/each}
      </ul>
    </details>
  {/if}
</section>

<style>
  .oplog {
    display: flex;
    flex-direction: column;
    min-height: 0;
    height: 100%;
  }
  h2 {
    margin: 0;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 2px 0;
  }
  .oplog > ul {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
  }
  li {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    align-items: center;
    height: var(--row-h, 24px);
    padding-right: 6px;
  }
  li:not(.day):hover {
    background: var(--hover);
  }
  .day {
    padding-left: 10px;
    font: 600 10.5px var(--mono);
    letter-spacing: 0.05em;
    text-transform: uppercase;
    color: var(--muted);
  }
  li.selected {
    background: var(--sel);
  }
  li.dead .t {
    color: var(--muted);
  }
  li.outside {
    display: block;
    height: auto;
    padding: 0;
  }
  li.outside:hover {
    background: none;
  }
  .line {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    height: 28px;
    padding: 0 10px;
    color: var(--muted);
    font-size: 11.5px;
    white-space: nowrap;
  }
  .line:hover:not(:disabled) {
    background: var(--hover);
  }
  .line::before,
  .line::after {
    content: "";
    border-top: 1px dashed var(--muted);
    opacity: 0.6;
  }
  .line::before {
    flex: 0 0 16px;
  }
  .line::after {
    flex: 1 0 8px;
  }
  .line b {
    padding-block: 4px;
    margin-block: -4px;
    font-weight: 600;
    color: var(--fg);
  }
  .changes li {
    grid-template-columns: 52px minmax(0, 1fr);
    gap: 6px;
    height: 22px;
    padding: 0 12px 0 50px;
    font-size: 12px;
    color: var(--muted);
  }
  li.undone .t,
  li.undone .tm {
    color: var(--muted);
    text-decoration: line-through;
  }
  .row {
    border: 0;
    background: transparent;
    font: inherit;
    color: inherit;
    text-align: left;
    height: auto;
    display: grid;
    grid-template-columns: 40px minmax(0, 1fr);
    gap: 6px;
    padding: 0 10px;
    cursor: default;
    white-space: nowrap;
  }
  .tm {
    color: var(--muted);
    font: 10.5px/var(--row-h, 24px) var(--mono);
  }
  .t {
    overflow-x: clip;
    text-overflow: ellipsis;
    line-height: var(--row-h, 24px);
  }
  .lk {
    border: 0;
    background: transparent;
    height: auto;
    color: var(--l0);
    font-size: 11px;
    padding: 0 6px;
    cursor: default;
  }
  .lk:hover:not(:disabled) {
    text-decoration: underline;
  }
  .lk:disabled {
    color: var(--muted);
  }
  .state {
    color: var(--muted);
    font-size: 11px;
    padding: 0 6px;
  }
  .card {
    display: grid;
    gap: 6px;
    padding: 8px 10px;
  }
  .card .ab {
    margin: 0;
  }
  .buttons {
    display: flex;
    gap: 6px;
    flex-wrap: wrap;
  }
  .note {
    color: var(--muted);
    padding: 10px;
    margin: 0;
  }
  .statsbar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 6px 10px;
    border-top: 1px solid var(--line);
    color: var(--muted);
    font-size: 11px;
  }
  .reflog {
    border-top: 1px solid var(--line);
    font-size: 11.5px;
  }
  .reflog summary {
    padding: 6px 10px;
    cursor: default;
    font-weight: 600;
    color: var(--muted);
  }
  .reflist {
    list-style: none;
    margin: 0;
    padding: 0 0 6px;
    max-height: 180px;
    overflow: auto;
  }
  .reflist li {
    display: grid;
    grid-template-columns: auto auto minmax(0, 1fr) auto;
    align-items: center;
    gap: 6px;
    padding: 2px 10px;
  }
  .selid {
    color: var(--muted);
    font-size: 10.5px;
  }
  .rsha {
    color: var(--l0);
    font-size: 11px;
  }
  .mono {
    font-family: var(--mono);
  }
  .ph .r {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
</style>
