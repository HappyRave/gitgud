use std::path::Path;

use super::{Opened, Session};
use crate::cli::GitCli;
use crate::oplog::OpLog;
use crate::proposals::{self, ProposalSummary};
use crate::repo::{Error, Repo};
use crate::worktrees::{self, WorktreeInfo};

impl Session {
    /// Lists all agent proposals in repo `id`, newest first.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Read`].
    pub fn proposals_list(&self, id: u32) -> Result<proposals::Inbox, Error> {
        let open = self.get(id)?;
        proposals::inbox(&open.repo)
    }

    /// Deletes a proposal that can't be read. Not in the op log.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`]; as [`proposals::remove_unreadable`].
    pub fn proposal_remove(&self, id: u32, proposal_id: &str) -> Result<Opened, Error> {
        self.exclusive_no_files(id, "Remove an unreadable proposal", |open, git| {
            proposals::remove_unreadable(&open.repo, git, proposal_id)
        })?;
        self.refresh(id)
    }

    /// Reads the diff for one file inside an agent proposal commit.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Refused`], or [`Error::Read`].
    pub fn proposal_file_diff(
        &self,
        id: u32,
        proposal_id: &str,
        path: &str,
    ) -> Result<crate::diff::FileDiff, Error> {
        let open = self.get(id)?;
        proposals::proposal_file_diff(&open.repo, proposal_id, path)
    }

    /// Approves an agent proposal (applying & committing onto current HEAD via `git commit`, undoable via Ctrl+Z).
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Refused`], or [`Error::Command`];
    /// [`Error::UndoesCommits`] when it would.
    pub fn proposal_approve(
        &self,
        id: u32,
        proposal_id: &str,
        message: Option<&str>,
        selected_paths: &[String],
    ) -> Result<Opened, Error> {
        self.approve(id, proposal_id, selected_paths, |repo, git| {
            proposals::approve_proposal(repo, git, proposal_id, message, selected_paths, false)
        })
    }

    /// As [`Session::proposal_approve`], even when it undoes earlier commits.
    ///
    /// # Errors
    /// As [`Session::proposal_approve`].
    pub fn proposal_approve_anyway(
        &self,
        id: u32,
        proposal_id: &str,
        message: Option<&str>,
        selected_paths: &[String],
    ) -> Result<Opened, Error> {
        self.approve(id, proposal_id, selected_paths, |repo, git| {
            proposals::approve_proposal(repo, git, proposal_id, message, selected_paths, true)
        })
    }

    /// Approves an agent proposal by staging its files, for the user to commit.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Refused`], or [`Error::Command`].
    pub fn proposal_stage(
        &self,
        id: u32,
        proposal_id: &str,
        selected_paths: &[String],
    ) -> Result<Opened, Error> {
        self.approve(id, proposal_id, selected_paths, |repo, git| {
            proposals::stage_proposal(repo, git, proposal_id, selected_paths)
        })
    }

    fn approve(
        &self,
        id: u32,
        proposal_id: &str,
        selected_paths: &[String],
        run: impl FnOnce(&Repo, &GitCli) -> Result<ProposalSummary, Error>,
    ) -> Result<Opened, Error> {
        self.write_with(id, "Approve proposal", |open, git| {
            let prop = proposals::get_proposal(&open.repo, proposal_id)?;
            let paths: Vec<String> = if selected_paths.is_empty() {
                prop.files.clone()
            } else {
                selected_paths.to_vec()
            };
            let label = format!("Approve proposal {}", prop.short_commit);
            OpLog::for_repo(&open.repo).record_approval(
                &open.repo,
                git,
                &label,
                &paths,
                proposal_id,
                || run(&open.repo, git),
            )?;
            Ok(label)
        })
    }

    /// Requests changes on a proposal with a review comment and returns the updated summary.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Refused`].
    pub fn proposal_request_changes(
        &self,
        id: u32,
        proposal_id: &str,
        comment: &str,
        path: Option<&str>,
    ) -> Result<ProposalSummary, Error> {
        self.exclusive_no_files(id, "Request changes", |open, _| {
            proposals::request_changes(&open.repo, proposal_id, comment, path)
        })
    }

    /// Rejects agent proposals in order, removes their hidden refs, and refreshes the graph.
    /// Stops at the first failure; the ones before it stay rejected.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Refused`], or [`Error::Command`].
    pub fn proposal_reject(
        &self,
        id: u32,
        proposal_ids: &[String],
        reason: Option<&str>,
    ) -> Result<Opened, Error> {
        let rejected = self.exclusive_no_files(id, "Reject proposals", |open, git| {
            proposal_ids.iter().try_for_each(|proposal_id| {
                proposals::reject_proposal(&open.repo, git, proposal_id, reason).map(drop)
            })
        });
        let opened = self.refresh(id)?;
        if rejected.is_err() {
            self.get(id)?.slot.report_change();
        }
        rejected.map(|()| opened)
    }

    /// Lists linked git worktrees attached to repo `id` (with dirty file counts).
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Read`].
    pub fn worktrees_list(&self, id: u32) -> Result<Vec<WorktreeInfo>, Error> {
        let open = self.get(id)?;
        let status = self.read_status_cached(&open, &open.repo)?;
        worktrees::list_worktrees(&open.repo, status.entries.len())
    }

    /// Captures uncommitted edits in linked `worktree_path` into a proposal on repo `id` and refreshes the graph.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Refused`], or [`Error::Command`].
    pub fn propose_from_worktree(
        &self,
        id: u32,
        worktree_path: &Path,
        message: &str,
        why: Option<&str>,
        agent: Option<&str>,
    ) -> Result<ProposalSummary, Error> {
        let summary = self.exclusive_no_files(id, "Propose from worktree", |open, git| {
            worktrees::propose_from_worktree(&open.repo, git, worktree_path, message, why, agent)
        })?;
        self.refresh(id)?;
        Ok(summary)
    }
}
