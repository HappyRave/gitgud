<script lang="ts">
  import type { Opened, Status } from "$lib/api";
  import { repoTab } from "$lib/repo/context";
  import { foldsDiff, type BodyLayout } from "$lib/windowFit";
  import { windowSize } from "$lib/windowSize.svelte";
  import DetailPane from "./DetailPane.svelte";
  import OpLogPanel from "./OpLogPanel.svelte";
  import PaneGuard from "./PaneGuard.svelte";
  import PlanDone from "./PlanDone.svelte";
  import PlanEditor from "./PlanEditor.svelte";
  import WorkingCopy from "./WorkingCopy.svelte";

  const { session, nav, actions, commands, edits, extras, watch } = repoTab();

  let {
    opened,
    status,
    layout,
    revision,
    busy,
    suspended,
    finding,
    findQuery,
  }: {
    opened: Opened;
    status: Status;
    layout: BodyLayout;
    revision: number;
    busy: boolean;
    suspended: boolean;
    finding: boolean;
    findQuery: string | null;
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
{:else if nav.detail && (nav.detail.kind !== "proposal" || nav.currentProposal)}
  <PaneGuard what={`The ${nav.detail.kind}`} of={nav.detail}>
    <DetailPane
      bind:detail={nav.detail}
      repoId={opened.id}
      root={opened.root}
      findQuery={finding ? findQuery : null}
      proposal={nav.currentProposal}
      {busy}
      {suspended}
    />
  </PaneGuard>
{:else if edits.done}
  {@const done = edits.done}
  <PlanDone
    {done}
    {busy}
    onundo={commands.runUndo}
    onforcepush={() => nav.openPush(true)}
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
{:else if nav.inspector === "oplog"}
  <PaneGuard what="The op log">
    <OpLogPanel
      repoId={opened.id}
      revision={revision + extras.opLogBump}
      {busy}
      stats={extras.opStats}
      reflog={extras.reflogEntries}
      onclose={() => {
        nav.inspector = "working";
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
      branch={session.branchName}
      {busy}
      {suspended}
      lastAction={session.lastAction}
      metaIssues={extras.metaIssues}
      locks={extras.locks}
      locksSupported={extras.locksSupported}
      overlap={session.merging || session.rebasing || session.sequencer ? null : watch.radar}
      stashes={extras.stashList}
      currentBranch={extras.currentBranch}
      hasRemote={(extras.branchData?.remotes.length ?? 0) > 0}
      pullAfterCommit={actions.pullAfterCommit}
      bind:selected={nav.selectedFile}
    />
  </PaneGuard>
{/if}
