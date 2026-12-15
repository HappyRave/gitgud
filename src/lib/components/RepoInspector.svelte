<script lang="ts">
  import type { Opened, Status } from "$lib/api";
  import type { OverlapWatch } from "$lib/overlap/watch.svelte";
  import type { HistoryEdits } from "$lib/plan/edits.svelte";
  import { getRepoActions } from "$lib/repo/actions.svelte";
  import type { RepoExtras } from "$lib/repo/extras.svelte";
  import type { RepoSession } from "$lib/repo/session.svelte";
  import { foldsDiff, type BodyLayout } from "$lib/windowFit";
  import { windowSize } from "$lib/windowSize.svelte";
  import DetailPane from "./DetailPane.svelte";
  import OpLogPanel from "./OpLogPanel.svelte";
  import PaneGuard from "./PaneGuard.svelte";
  import PlanDone from "./PlanDone.svelte";
  import PlanEditor from "./PlanEditor.svelte";
  import WorkingCopy from "./WorkingCopy.svelte";

  const actions = getRepoActions()!;

  let {
    opened,
    status,
    layout,
    revision,
    busy,
    suspended,
    finding,
    findQuery,
    session,
    edits,
    extras,
    watch,
  }: {
    opened: Opened;
    status: Status;
    layout: BodyLayout;
    revision: number;
    busy: boolean;
    suspended: boolean;
    finding: boolean;
    findQuery: string | null;
    session: RepoSession;
    edits: HistoryEdits;
    extras: RepoExtras;
    watch: OverlapWatch;
  } = $props();

  let workingCopy = $state<ReturnType<typeof WorkingCopy> | null>(null);
  const planning = $derived(edits.planning);

  export function focusWorking() {
    workingCopy?.focus();
  }

  export function focusCommit() {
    workingCopy?.focusCommit();
  }
</script>

{#if planning}
  {#key planning}
    <PaneGuard what="The plan">
      <PlanEditor
        repoId={opened.id}
        plan={planning.plan}
        preset={planning.preset}
        branches={extras.branchData?.local.filter((b) => !b.current).map((b) => b.name) ?? []}
        {busy}
        onpreview={(rows) => edits.showPreview(rows)}
        onstart={(run) => edits.start(run)}
        oncancel={() => edits.close()}
      />
    </PaneGuard>
  {/key}
{:else if actions.detail && (actions.detail.kind !== "proposal" || actions.currentProposal)}
  <PaneGuard what={`The ${actions.detail.kind}`} of={actions.detail}>
    <DetailPane
      bind:detail={actions.detail}
      repoId={opened.id}
      root={opened.root}
      findQuery={finding ? findQuery : null}
      proposal={actions.currentProposal}
      {busy}
      {suspended}
    />
  </PaneGuard>
{:else if edits.done}
  {@const done = edits.done}
  <PlanDone
    {done}
    {busy}
    onundo={actions.runUndo}
    onforcepush={() => {
      actions.ask = { kind: "push", initialForce: true };
    }}
    onopenpr={() => actions.openPrForBranch(done.branch)}
  >
    <PaneGuard what="The op log">
      <OpLogPanel
        repoId={opened.id}
        revision={revision + extras.opLogBump}
        {busy}
        stats={extras.opStats}
        reflog={extras.reflogEntries}
      />
    </PaneGuard>
  </PlanDone>
{:else if actions.inspector === "oplog"}
  <PaneGuard what="The op log">
    <OpLogPanel
      repoId={opened.id}
      revision={revision + extras.opLogBump}
      {busy}
      stats={extras.opStats}
      reflog={extras.reflogEntries}
      onclose={() => {
        actions.inspector = "working";
      }}
    />
  </PaneGuard>
{:else}
  <PaneGuard what="The working copy" of={revision}>
    <WorkingCopy
      bind:this={workingCopy}
      repoId={opened.id}
      stats={extras.stats}
      {status}
      foldDiff={foldsDiff(layout, windowSize.height)}
      {revision}
      branch={actions.branchName}
      {busy}
      {suspended}
      lastAction={session.lastAction}
      metaIssues={extras.metaIssues}
      locks={extras.locks}
      lfsPatterns={extras.lfs?.trackedPatterns ?? []}
      locksSupported={extras.locksSupported}
      overlap={session.merging || session.rebasing || session.sequencer ? null : watch.radar}
      stashes={extras.stashList}
      currentBranch={extras.currentBranch}
      hasRemote={(extras.branchData?.remotes.length ?? 0) > 0}
      pullAfterCommit={actions.pullAfterCommit}
      bind:selected={actions.selectedFile}
    />
  </PaneGuard>
{/if}
