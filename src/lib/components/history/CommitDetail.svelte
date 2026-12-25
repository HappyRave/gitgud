<script lang="ts">
  import { commitDetail, commitFileDiff, commitStats, commitUnityDiff, type CommitDetail } from "$lib/api";
  import { fullDate, longDate } from "$lib/time";
  import type { MenuItem } from "$lib/menu";
  import RevisionDetail from "./RevisionDetail.svelte";

  let {
    repoId,
    commit,
    root = null,
    actions,
    onlaunchfail,
    onhistory,
    onblame,
    onclose,
    findQuery = null,
  }: {
    repoId: number;
    commit: string;
    /** The history's find query: the first changed file matching it opens first, marked. */
    findQuery?: string | null;
    /** The work tree, for the file rows' Explorer / terminal / editor menu. */
    root?: string | null;
    /** What can be done with the commit, a row under the diff. */
    actions?: (detail: CommitDetail) => MenuItem[];
    onlaunchfail?: (err: unknown) => void;
    onhistory?: (path: string) => void;
    onblame?: (path: string, rev: string) => void;
    onclose: () => void;
  } = $props();

  let fullBody = $state(false);
  $effect(() => {
    void commit;
    fullBody = false;
  });
</script>

{#snippet card(detail: CommitDetail)}
  <h2 title={detail.subject}>{detail.subject}</h2>
  <!-- Always two lines tall, so the card is the same height for every commit. -->
  <div class="body-row">
    <p class="body" class:clamp={!fullBody} class:none={!detail.body}>{detail.body || "No description"}</p>
    {#if detail.body.includes("\n") || detail.body.length > 120}
      <button type="button" class="bare more" onclick={() => (fullBody = !fullBody)}>{fullBody ? "Less" : "More"}</button>
    {/if}
  </div>
  <dl>
    <dt>Author</dt>
    <dd>{detail.author.name} &lt;{detail.author.email}&gt; · <span title={fullDate(detail.author.time)}>{longDate(detail.author.time)}</span></dd>
    <dt>Commit</dt>
    <dd class="mono">{detail.id}</dd>
    <dt>Parents</dt>
    <dd class="mono">{detail.parents.map((p) => p.slice(0, 7)).join(", ") || "none (root commit)"}</dd>
  </dl>
{/snippet}

{#snippet commitActions(detail: CommitDetail)}
  {#each actions?.(detail) ?? [] as item (item.label)}
    <button type="button" disabled={item.disabled || !!item.why} title={item.why ?? item.hint} onclick={item.run}>{item.label}</button>
  {/each}
{/snippet}

{#key commit}
  <RevisionDetail
    {repoId}
    kind="Commit"
    tag={commit.slice(0, 7)}
    revision={commit}
    load={() => commitDetail(repoId, commit)}
    loadStats={() => commitStats(repoId, commit)}
    loadDiff={(path, ws) => commitFileDiff(repoId, commit, path, ws)}
    loadUnity={(path) => commitUnityDiff(repoId, commit, path)}
    versions={(d) => ({
      before: d.parents[0] ? { label: `Parent ${d.parents[0].slice(0, 7)}`, at: { at: "parent", commit } } : null,
      after: { label: d.shortId, at: { at: "commit", commit } },
    })}
    filesLabel="Changed files"
    {root}
    {onlaunchfail}
    {onhistory}
    {onblame}
    {onclose}
    {findQuery}
    {card}
    actions={actions ? commitActions : undefined}
  />
{/key}

<style>
  h2 {
    font: 600 14px var(--display);
    margin: 0;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .body-row {
    display: flex;
    align-items: flex-end;
    gap: 8px;
  }
  .body {
    flex: 1;
    min-width: 0;
    white-space: pre-wrap;
    margin: 0;
    line-height: 18px;
    min-height: 36px;
  }
  .body.clamp {
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
    height: 36px;
  }
  .body.none {
    color: var(--muted);
    font-style: italic;
  }
  .more {
    flex: none;
    color: var(--l0);
    font-size: 11px;
    line-height: 18px;
  }
  dl {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr);
    gap: 1px 10px;
    margin: 0;
    font-size: 11.5px;
    color: var(--muted);
  }
  dd {
    margin: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
</style>
