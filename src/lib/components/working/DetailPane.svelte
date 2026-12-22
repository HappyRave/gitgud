<script lang="ts" module>
  export type ProposalFocus = "approve" | "changes";

  /** What the inspector shows instead of the working copy. */
  export type Detail =
    | { kind: "commit"; id: string }
    | { kind: "stash"; index: number }
    | { kind: "proposal"; id: string; focus?: ProposalFocus }
    /** A file's history or blame; Close goes back to the commit it was opened from, if any. */
    | { kind: "file"; path: string; mode: "history" | "blame"; rev: string | null; from: string | null };

  /** The commit the inspector is about: the one shown, or the one a file's history was opened from. */
  export function detailCommit(detail: Detail | null): string | null {
    return detail?.kind === "commit" ? detail.id : detail?.kind === "file" ? detail.from : null;
  }
</script>

<script lang="ts">
  import type { CommitDetail as CommitDetailData, ProposalSummary } from "$lib/api";
  import { getRepoTab } from "$lib/repo/context";
  import type { MenuItem } from "$lib/components/chrome/ContextMenu.svelte";
  import CommitDetail from "$lib/components/history/CommitDetail.svelte";
  import FileHistoryBlame from "$lib/components/history/FileHistoryBlame.svelte";
  import ProposalView from "$lib/components/repo/ProposalView.svelte";
  import StashDetail from "$lib/components/history/StashDetail.svelte";

  const { session, nav, actions, menus } = getRepoTab();

  let {
    detail = $bindable(),
    repoId,
    root,
    proposal,
    busy,
    onstash = actions?.stashWrite ?? (async () => false),
    onapprove = actions?.approveProposal ?? (() => {}),
    onrequestchanges = actions?.requestProposalChanges ?? (() => {}),
    onreject = actions?.rejectSingleProposal ?? (() => {}),
    onlaunchfail = session?.reportError ?? (() => {}),
    onselectcommit = nav?.inspectCommit ?? (() => {}),
    commitActions = menus?.commitDetailActions,
    onclose = nav?.closeDetail ?? (() => {}),
    findQuery = null,
    suspended = false,
  }: {
    /** The history's find query, for the commit view's file pick. */
    findQuery?: string | null;
    detail: Detail | null;
    repoId: number;
    root: string;
    /** The proposal `detail` names, when it names one. */
    proposal: ProposalSummary | null;
    busy: boolean;
    suspended?: boolean;
    /** Resolves whether the stash write succeeded. */
    onstash?: (kind: "apply" | "pop" | "drop", index: number) => Promise<boolean>;
    onapprove?: (id: string, message: string, paths: string[]) => void;
    onrequestchanges?: (id: string, comment: string) => void;
    onreject?: (id: string) => void;
    onlaunchfail?: (err: unknown) => void;
    /** A commit picked in a file's history. */
    onselectcommit?: (id: string) => void;
    /** A shown commit's actions (branch, tag, cherry-pick, revert, reset). */
    commitActions?: (commit: CommitDetailData) => MenuItem[];
    /** Back to the working copy; the graph row goes too. */
    onclose?: () => void;
  } = $props();

  const close = () => onclose();

  function fileView(path: string, mode: "history" | "blame", rev: string | null) {
    detail = { kind: "file", path, mode, rev, from: detailCommit(detail) };
  }

  async function stashThenClose(kind: "pop" | "drop", index: number) {
    if (await onstash(kind, index)) {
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
    onapprove={(message, paths) => onapprove(p.id, message, paths)}
    onrequestchanges={(comment) => onrequestchanges(p.id, comment)}
    onreject={() => onreject(p.id)}
    onclose={close}
  />
{:else if detail?.kind === "stash"}
  {@const index = detail.index}
  <StashDetail
    {repoId}
    {index}
    {busy}
    onapply={() => onstash("apply", index)}
    onpop={() => stashThenClose("pop", index)}
    ondrop={() => stashThenClose("drop", index)}
    onclose={close}
  />
{:else if detail?.kind === "file"}
  {@const from = detail.from}
  <FileHistoryBlame
    {repoId}
    path={detail.path}
    initialMode={detail.mode}
    rev={detail.rev}
    {from}
    {onselectcommit}
    onclose={() => (from ? (detail = { kind: "commit", id: from }) : close())}
  />
{:else if detail?.kind === "commit"}
  <CommitDetail
    {repoId}
    commit={detail.id}
    {root}
    actions={commitActions}
    {onlaunchfail}
    onhistory={(p) => fileView(p, "history", null)}
    onblame={(p, rev) => fileView(p, "blame", rev)}
    onclose={close}
    {findQuery}
  />
{/if}
