<script lang="ts">
  import type { Opened, Status } from "$lib/api";
  import { repoTab } from "$lib/repo/context";
  import { foldsDiff, type BodyLayout } from "$lib/windowFit";
  import { windowSize } from "$lib/windowSize.svelte";
  import DetailPane from "$lib/components/working/DetailPane.svelte";
  import OpLogPanel from "$lib/components/history/OpLogPanel.svelte";
  import PaneGuard from "$lib/components/chrome/PaneGuard.svelte";
  import PlanDone from "$lib/components/history/PlanDone.svelte";
  import PlanEditor from "$lib/components/history/PlanEditor.svelte";
  import WorkingCopy from "$lib/components/working/WorkingCopy.svelte";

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
    <WorkingCopy bind:this={workingCopy} foldDiff={foldsDiff(layout, windowSize.height)} {suspended} />
  </PaneGuard>
{/if}
