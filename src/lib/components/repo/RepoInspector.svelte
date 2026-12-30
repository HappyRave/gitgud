<script lang="ts">
  import { repoTab } from "$lib/repo/context";
  import { foldsDiff, type BodyLayout } from "$lib/windowFit";
  import { windowSize } from "$lib/windowSize.svelte";
  import DetailPane from "$lib/components/working/DetailPane.svelte";
  import OpLogPanel from "$lib/components/history/OpLogPanel.svelte";
  import PaneGuard from "$lib/components/chrome/PaneGuard.svelte";
  import PlanDone from "$lib/components/history/PlanDone.svelte";
  import PlanEditor from "$lib/components/history/PlanEditor.svelte";
  import WorkingCopy from "$lib/components/working/WorkingCopy.svelte";

  const { session, nav, actions, commands, edits, extras } = repoTab();

  let {
    repoId,
    layout,
    suspended,
    findQuery,
  }: {
    repoId: number;
    layout: BodyLayout;
    suspended: boolean;
    /** The history's find query while it is open. */
    findQuery: string | null;
  } = $props();

  let workingCopy = $state<ReturnType<typeof WorkingCopy> | null>(null);
  const planning = $derived(edits.planning);
  const busy = $derived(session.busy);
  const foldDiff = $derived(foldsDiff(layout, windowSize.height));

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
        {repoId}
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
    <DetailPane {repoId} {findQuery} {foldDiff} {suspended} />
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
      <OpLogPanel />
    </PaneGuard>
  </PlanDone>
{:else if nav.inspector === "oplog"}
  <PaneGuard what="The op log">
    <OpLogPanel onclose={() => (nav.inspector = "working")} />
  </PaneGuard>
{:else}
  <PaneGuard what="The working copy" of={session.revision}>
    <WorkingCopy bind:this={workingCopy} {foldDiff} {suspended} />
  </PaneGuard>
{/if}
