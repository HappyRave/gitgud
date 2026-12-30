<script lang="ts">
  import { stashDetail, stashFileDiff, stashStats, type CommitDetail } from "$lib/api";
  import { longDate } from "$lib/time";
  import RevisionDetail from "./RevisionDetail.svelte";

  let {
    repoId,
    index,
    busy = false,
    onapply,
    onpop,
    ondrop,
    onclose,
    foldDiff = false,
    suspended = false,
  }: {
    repoId: number;
    index: number;
    busy?: boolean;
    onapply: () => void;
    onpop: () => void;
    ondrop: () => void;
    onclose: () => void;
    foldDiff?: boolean;
    suspended?: boolean;
  } = $props();
</script>

{#snippet card(detail: CommitDetail)}
  <h2>{detail.subject}</h2>
  <div class="ab">Saved {longDate(detail.author.time)} · undoable with Ctrl+Z</div>
  <div class="acts">
    <button class="pri" disabled={busy} onclick={onpop}>Pop</button>
    <button disabled={busy} onclick={onapply}>Apply</button>
    <button class="bad" disabled={busy} onclick={ondrop}>Drop</button>
  </div>
{/snippet}

{#key index}
  <RevisionDetail
    {repoId}
    kind="Stash"
    tag={`stash@{${index}}`}
    revision={String(index)}
    load={() => stashDetail(repoId, index)}
    loadStats={() => stashStats(repoId, index)}
    loadDiff={(path, ws) => stashFileDiff(repoId, index, path, ws)}
    versions={(d) => ({
      before: { label: "Before the stash", at: { at: "parent", commit: d.id } },
      after: { label: `stash@{${index}}`, at: { at: "commit", commit: d.id } },
    })}
    filesLabel="Stashed files"
    {onclose}
    {card}
    {foldDiff}
    {suspended}
  />
{/key}

<style>
  h2 {
    font: 600 14px var(--display);
    margin: 0;
  }
  .acts {
    display: flex;
    gap: 6px;
  }
</style>
