import {
  proposalApprove,
  proposalReject,
  proposalRemove,
  proposalRequestChanges,
  proposeFromWorktree,
  repoRefsExtras,
  repoStatusExtras,
  type Opened,
  type ProposalSummary,
  type WorktreeInfo,
} from "$lib/api";
import type { RepoActionsDeps } from "../actions.svelte";
import { confirmable } from "./confirmable";

export function createProposalActions(
  deps: RepoActionsDeps,
  write: (run: (id: number) => Promise<Opened>, done: string | undefined, label: string) => Promise<boolean>,
) {
  /** Closes the open proposal when it's one of those just `done`; you may have opened something else since. */
  const closeProposal = (done: boolean, proposalIds: string[]) => {
    const { nav } = deps;
    if (done && nav.detail?.kind === "proposal" && proposalIds.includes(nav.detail.id)) {
      nav.detail = null;
    }
  };

  const rejectProposals = async (proposalIds: string[]) => {
    const { session, extras } = deps;
    const n = proposalIds.length;
    const id = session.opened?.id ?? null;
    const ok = await write(
      (repoId) => proposalReject(repoId, proposalIds),
      n === 1 ? "Proposal rejected" : `${n} proposals rejected`,
      n === 1 ? "Rejecting proposal…" : `Rejecting ${n} proposals…`,
    );
    if (!ok && id !== null && session.current(id)) {
      // The ones before a failure are rejected already.
      try {
        const res = await repoStatusExtras(id, false);
        if (session.current(id) && res.proposals) {
          extras.showInbox(res.proposals);
        } else if (res.proposalsError) {
          console.error("proposals refresh:", res.proposalsError);
        }
      } catch (err) {
        console.error("proposals refresh:", err);
      }
    }
    closeProposal(ok, proposalIds);
  };

  const commitProposal = async (proposalId: string, message: string, selectedPaths: string[], undoCommits = false) => {
    const { session, nav } = deps;
    const id = session.id;
    const refused = await confirmable(
      session,
      (id) => proposalApprove(id, proposalId, selectedPaths, message, true, undoCommits),
      "Proposal approved and committed · Ctrl+Z undoes it",
      "Committing proposal…",
    );
    if (refused?.kind === "undoesCommits" && id !== null && session.current(id)) {
      nav.ask = {
        kind: "undoCommits",
        reversions: refused.reversions,
        run: () => void commitProposal(proposalId, message, selectedPaths, true),
      };
    }
    closeProposal(!refused, [proposalId]);
  };

  /** Stages the proposal's files and hands its message to the commit box. */
  const stageProposal = async (proposal: ProposalSummary, message: string, selectedPaths: string[]) => {
    const { session, nav } = deps;
    const id = session.id;
    const ok = await write(
      (repoId) => proposalApprove(repoId, proposal.id, selectedPaths, message, false),
      "Proposal approved and staged · Ctrl+Z undoes it",
      "Staging proposal…",
    );
    if (!ok || id === null || !session.current(id)) {
      return;
    }
    session.proposed.add(proposal, message);
    if (nav.detail?.kind === "proposal" && nav.detail.id === proposal.id) {
      nav.goToCommit();
    }
  };

  return {
    approveProposal: (proposal: ProposalSummary, message: string, selectedPaths: string[], commit: boolean) =>
      commit ? commitProposal(proposal.id, message, selectedPaths) : stageProposal(proposal, message, selectedPaths),
    requestProposalChanges: (proposalId: string, comment: string) => {
      const { session, extras } = deps;
      return session.call("Requesting changes…", async (id) => {
        const updated = await proposalRequestChanges(id, proposalId, comment);
        extras.proposalList = extras.proposalList.map((p) => (p.id === updated.id ? updated : p));
        return "Requested changes on proposal";
      });
    },
    rejectProposals,
    removeUnreadableProposal: (proposalId: string) =>
      write((id) => proposalRemove(id, proposalId), "Unreadable proposal removed", "Removing proposal…"),
    rejectSingleProposal: (proposalId: string) => {
      void rejectProposals([proposalId]);
    },
    proposeWorktree: (wt: WorktreeInfo) => {
      const { session, extras } = deps;
      return session.call(`Importing ${wt.branch ?? wt.path}…`, async (id) => {
        const created = await proposeFromWorktree(
          id,
          wt.path,
          `Worktree changes from ${wt.branch ?? "detached"}`,
          "Imported from linked agent worktree",
          "worktree",
        );
        extras.proposalList = [created, ...extras.proposalList.filter((p) => p.id !== created.id)];
        deps.nav.showProposal(created.id);
        // The proposal is made; a failed re-read is told and the old list stays.
        repoRefsExtras(id).then((res) => {
          if (res.worktrees) {
            extras.worktreeList = res.worktrees;
          } else if (res.worktreesError) {
            session.reportError(res.worktreesError);
          }
        }, session.reportError);
        return `Proposed changes from ${wt.branch ?? wt.path}`;
      });
    },
  };
}
