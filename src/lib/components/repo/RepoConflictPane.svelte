<script lang="ts">
  import type { MergeState } from "$lib/api";
  import { repoTab } from "$lib/repo/context";
  import ConflictView from "$lib/components/merge/ConflictView.svelte";
  import OpLogPanel from "$lib/components/history/OpLogPanel.svelte";

  const { session, nav, actions, conflicts, extras } = repoTab();

  let {
    repoId,
    merge,
    suspended,
  }: {
    repoId: number;
    /** The stopped merge, rebase step or cherry-pick. */
    merge: MergeState;
    suspended: boolean;
  } = $props();

  const merging = $derived(session.merging);
  const rebasing = $derived(session.rebasing);
  const sequencer = $derived(session.sequencer);
  const busy = $derived(session.busy);
</script>

{#snippet opLogView()}
  <OpLogPanel onclose={() => (nav.inspector = "working")} />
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
  stop={merging ? "" : rebasing ? `step ${rebasing.step}` : (sequencer?.commit ?? "")}
  revision={session.revision}
  branch={rebasing && !merging ? `${rebasing.onto} (rebased so far)` : session.branchName}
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
