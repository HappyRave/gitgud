<script lang="ts">
  import type { MergeState, RebaseState, SequencerState } from "$lib/api";
  import type { Conflicts } from "$lib/merge/conflicts.svelte";
  import { getRepoTab, type RepoTab } from "$lib/repo/context";
  import type { RepoExtras } from "$lib/repo/extras.svelte";
  import ConflictView from "./ConflictView.svelte";
  import OpLogPanel from "./OpLogPanel.svelte";

  const { session, nav, actions } = getRepoTab() as RepoTab;

  let {
    repoId,
    merge,
    revision,
    merging,
    rebasing,
    sequencer,
    conflicts,
    extras,
    busy,
    suspended,
  }: {
    repoId: number;
    merge: MergeState;
    revision: number;
    merging: MergeState | null;
    rebasing: RebaseState | null;
    sequencer: SequencerState | null;
    conflicts: Conflicts;
    extras: RepoExtras;
    busy: boolean;
    suspended: boolean;
  } = $props();
</script>

{#snippet opLogView()}
  <OpLogPanel
    {repoId}
    revision={revision + extras.opLogBump}
    {busy}
    stats={extras.opStats}
    reflog={extras.reflogEntries}
    onclose={() => {
      nav.inspector = "working";
    }}
  />
{/snippet}

{#snippet continueOp()}
  {#if rebasing}
    <section class="pane" aria-label="Step resolved">
      <div class="ph">Step {rebasing.step} of {rebasing.total} resolved</div>
      <div class="empty">
        <b>Every file of "{rebasing.subject}" is resolved</b>
        <span>Continue commits it and applies the next {rebasing.total - rebasing.step || "no"} commit{rebasing.total - rebasing.step === 1 ? "" : "s"}.</span>
        <span><button class="pri" disabled={busy} onclick={() => conflicts.stepRebase("continue")}>Continue rebase</button></span>
      </div>
    </section>
  {:else if sequencer}
    {@const verb = sequencer.kind === "cherryPick" ? "cherry-pick" : "revert"}
    <section class="pane" aria-label="Conflicts resolved">
      <div class="ph">{sequencer.shortId} resolved</div>
      <div class="empty">
        <b>Every file of "{sequencer.subject}" is resolved</b>
        <span>Continue commits the {verb}.</span>
        <span><button class="pri" disabled={busy} onclick={() => conflicts.stepSequencer("continue")}>Continue {verb}</button></span>
      </div>
    </section>
  {/if}
{/snippet}

<ConflictView
  {repoId}
  {merge}
  {revision}
  branch={rebasing && !merging ? `${rebasing.onto} (rebased so far)` : session.branchName}
  how={conflicts.how}
  bind:message={() => conflicts.draft, (v) => { conflicts.messageEdit = v; }}
  {busy}
  {suspended}
  unityInfo={extras.unityState}
  locks={extras.locks}
  onresolvewith={conflicts.resolveText}
  onresolveside={conflicts.resolvePick}
  onresolveunity={conflicts.resolveUnity}
  oncommit={conflicts.commit}
  onsetupSmartMerge={actions.setupAndRemergeUnity}
  onremergeUnity={conflicts.remergeUnity}
  onconfirmVerify={conflicts.confirmVerify}
  children={nav.inspector ==="oplog" ? opLogView : undefined}
  whenResolved={merging ? undefined : continueOp}
/>
