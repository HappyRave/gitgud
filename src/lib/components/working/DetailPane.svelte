<script lang="ts">
  import { repoTab } from "$lib/repo/context";
  import { detailCommit, type StashRef } from "$lib/repo/detail";
  import CommitDetail from "$lib/components/history/CommitDetail.svelte";
  import FileHistoryBlame from "$lib/components/history/FileHistoryBlame.svelte";
  import ProposalView from "$lib/components/repo/ProposalView.svelte";
  import StashDetail from "$lib/components/history/StashDetail.svelte";

  const { session, nav, actions, menus } = repoTab();

  let {
    repoId,
    findQuery = null,
    foldDiff = false,
    suspended = false,
  }: {
    repoId: number;
    /** The history's find query, for the commit view's file pick. */
    findQuery?: string | null;
    /** A short or stacked window: a file's diff opens over the list. */
    foldDiff?: boolean;
    suspended?: boolean;
  } = $props();

  const detail = $derived(nav.detail);
  /** The proposal `detail` names, when it names one. */
  const proposal = $derived(nav.currentProposal);
  const busy = $derived(session.busy);
  const close = nav.closeDetail;

  function fileView(path: string, mode: "history" | "blame", rev: string | null) {
    nav.detail = { kind: "file", path, mode, rev, from: detailCommit(detail) };
  }

  async function stashThenClose(kind: "pop" | "drop", stash: StashRef) {
    if (await actions.stashWrite(kind, stash)) {
      close();
    }
  }
</script>

{#if detail?.kind === "proposal" && proposal}
  {@const p = proposal}
  <ProposalView
    {repoId}
    proposal={p}
    focus={detail.focus}
    {busy}
    {suspended}
    staged={session.status?.entries.filter((e) => e.index).length ?? 0}
    onapprove={(message, paths, commit) => actions.approveProposal(p, message, paths, commit)}
    onrequestchanges={(comment) => actions.requestProposalChanges(p.id, comment)}
    onreject={() => actions.rejectSingleProposal(p.id)}
    onclose={close}
  />
{:else if detail?.kind === "stash"}
  {@const stash = detail}
  <StashDetail
    {repoId}
    index={stash.index}
    {busy}
    onapply={() => actions.stashWrite("apply", stash)}
    onpop={() => stashThenClose("pop", stash)}
    ondrop={() => stashThenClose("drop", stash)}
    onclose={close}
    {foldDiff}
    {suspended}
  />
{:else if detail?.kind === "file"}
  {@const from = detail.from}
  <FileHistoryBlame
    {repoId}
    path={detail.path}
    initialMode={detail.mode}
    rev={detail.rev}
    {from}
    onselectcommit={nav.inspectCommit}
    onclose={() => (from ? (nav.detail = { kind: "commit", id: from }) : close())}
  />
{:else if detail?.kind === "commit"}
  <CommitDetail
    {repoId}
    commit={detail.id}
    root={session.root}
    actions={menus.commitDetailActions}
    onlaunchfail={session.reportError}
    onhistory={(p) => fileView(p, "history", null)}
    onblame={(p, rev) => fileView(p, "blame", rev)}
    onclose={close}
    {findQuery}
    {foldDiff}
    {suspended}
  />
{/if}
