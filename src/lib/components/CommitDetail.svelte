<script lang="ts">
  import { commitDetail, commitFileDiff, commitUnityDiff, type CommitDetail } from "$lib/api";
  import RevisionDetail from "./RevisionDetail.svelte";

  let {
    repoId,
    commit,
    root = null,
    onlaunchfail,
    onhistory,
    onblame,
    onclose,
  }: {
    repoId: number;
    commit: string;
    /** The work tree, for the file rows' Explorer / terminal / editor menu. */
    root?: string | null;
    onlaunchfail?: (message: string) => void;
    onhistory?: (path: string) => void;
    onblame?: (path: string, rev: string) => void;
    onclose: () => void;
  } = $props();

  const date = (seconds: number) => new Date(seconds * 1000).toLocaleString();
</script>

{#snippet card(detail: CommitDetail)}
  <h2>{detail.subject}</h2>
  {#if detail.body}
    <p class="body">{detail.body}</p>
  {/if}
  <dl>
    <dt>Author</dt>
    <dd>{detail.author.name} &lt;{detail.author.email}&gt; · {date(detail.author.time)}</dd>
    <dt>Commit</dt>
    <dd class="mono">{detail.id}</dd>
    <dt>Parents</dt>
    <dd class="mono">{detail.parents.map((p) => p.slice(0, 7)).join(", ") || "none (root commit)"}</dd>
  </dl>
{/snippet}

<RevisionDetail
  {repoId}
  kind="Commit"
  tag={commit.slice(0, 7)}
  revision={commit}
  load={() => commitDetail(repoId, commit)}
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
  {card}
/>

<style>
  h2 {
    font: 600 14px var(--display);
    margin: 0;
  }
  .body {
    white-space: pre-wrap;
    margin: 0;
  }
  dl {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: 1px 10px;
    margin: 0;
    font-size: 11.5px;
    color: var(--muted);
  }
  dd {
    margin: 0;
    overflow-wrap: anywhere;
  }
  .mono {
    font-family: var(--mono);
  }
</style>
