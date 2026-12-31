use std::sync::Arc;

use serde::Serialize;

use super::write::Touched;
use super::{Opened, Session, lock};
use crate::blame::{BlameLine, FileCommit};
use crate::cli::GitCli;
use crate::graph::Row;
use crate::history::{Action, HistoryPlan, PlanPrediction, Step};
use crate::oplog::{
    KEEP_ENTRIES, KEEP_SECONDS, OpEntry, OpLog, OpLogStats, Stepped, label_amend, label_commit,
};
use crate::ops::{CommitOptions, ResetMode};
use crate::reflog::ReflogEntry;
use crate::repo::{self, Error, Repo};
use crate::reversions::Reversion;
use crate::task::Cancel;

/// A history plan's prediction and the size of its graph preview.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PlanPreview {
    pub prediction: PlanPrediction,
    /// Rows of the preview graph.
    pub rows: usize,
}

pub(super) fn short_ref(s: &str) -> String {
    s.chars().take(7).collect()
}

/// The outcome of an undo or redo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Reverted {
    pub opened: Opened,
    /// The action that was undone or redone.
    pub action: String,
    /// The proposal id when the entry was a proposal approval.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proposal_id: Option<String>,
}

impl Session {
    /// The history plan of repo `id` from commit `from` up to HEAD.
    ///
    /// # Errors
    /// See [`Repo::history_plan`].
    pub fn history_plan(&self, id: u32, from: &str) -> Result<HistoryPlan, Error> {
        self.get(id)?.repo.history_plan(&*self.git()?, from)
    }

    /// Predicts `steps` replayed onto `onto` and lays out the graph with the
    /// result drawn in, for [`Session::preview_rows`]. Touches nothing. A newer
    /// preview of the same repo stops this one.
    ///
    /// # Errors
    /// See [`Repo::predict_plan`].
    pub fn plan_preview(
        &self,
        id: u32,
        onto: &str,
        base: &str,
        steps: &[Step],
    ) -> Result<PlanPreview, Error> {
        let open = self.get(id)?;
        let git = &self.git()?;
        let cancel = Cancel::default();
        open.slot.prediction.start(&cancel);
        // In-process: the plan editor asks again on every edit, one rev per step.
        let gix = open.repo.gix();
        let oid = |rev: &str| -> Result<gix::ObjectId, Error> {
            Ok(gix
                .rev_parse_single(rev)
                .map_err(repo::read_err)?
                .object()
                .map_err(repo::read_err)?
                .peel_to_commit()
                .map_err(repo::read_err)?
                .id)
        };
        let replaced = steps
            .iter()
            .map(|s| oid(&s.id))
            .collect::<Result<Vec<_>, _>>()?;
        let (head, onto_id) = (oid("HEAD")?, oid(onto)?);
        let key = (
            head,
            onto_id,
            base.to_owned(),
            steps.iter().map(|s| (s.id.clone(), s.action)).collect(),
        );
        let kept = lock(&open.slot.predicted)
            .as_ref()
            .filter(|(k, _)| *k == key)
            .map(|(_, p)| p.clone());
        let prediction = match kept {
            Some(p) => p,
            None => {
                let p = open.repo.predict_plan(git, onto, base, steps, &cancel)?;
                *lock(&open.slot.predicted) = Some((key, p.clone()));
                p
            }
        };
        let ghosts = open.repo.plan_ghosts(steps, &prediction)?;
        let graph = open.graph.preview(head, onto_id, ghosts, &replaced)?;
        let rows = graph.len();
        let mut preview = lock(&open.slot.preview);
        // A newer plan's preview isn't replaced by an older one finishing late.
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        *preview = Some(Arc::new(graph));
        Ok(PlanPreview { prediction, rows })
    }

    /// Drops repo `id`'s plan preview, its graph included, and stops one under way: the
    /// plan was closed.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`].
    pub fn plan_preview_end(&self, id: u32) -> Result<(), Error> {
        let open = self.get(id)?;
        open.slot.prediction.stop();
        lock(&open.slot.preview).take();
        lock(&open.slot.predicted).take();
        Ok(())
    }

    /// Rows of the last [`Session::plan_preview`] of repo `id`.
    ///
    /// # Errors
    /// [`Error::Refused`] when there is no preview, or a read error.
    pub fn preview_rows(&self, id: u32, start: usize, count: usize) -> Result<Vec<Row>, Error> {
        let open = self.get(id)?;
        let graph = lock(&open.slot.preview)
            .clone()
            .ok_or_else(|| Error::Refused("no plan is being previewed".into()))?;
        graph.rows(&open.repo, start, count)
    }

    /// Runs a history plan: `git rebase -i` onto `onto`. Stops on a conflict or
    /// an Edit step. One op-log entry, so Ctrl+Z undoes the whole rebase.
    ///
    /// # Errors
    /// See [`Repo::run_plan`].
    pub fn run_plan(
        &self,
        id: u32,
        onto: &str,
        base: &str,
        steps: &[Step],
        update_refs: bool,
    ) -> Result<Opened, Error> {
        self.write_with(id, "Edit history", |open, git| {
            let branch = open.repo.ensure_can_edit()?;
            let in_place = open.repo.resolves_to(git, onto, base)?;
            let paths = open.repo.rebase_paths(git, onto)?;
            let action = Repo::plan_label(&branch, (!in_place).then_some(onto), steps);
            lock(&open.slot.preview).take();
            OpLog::for_repo(&open.repo).record_destructive(
                &open.repo,
                git,
                &action,
                &paths,
                || {
                    open.repo
                        .run_plan(git, onto, base, steps, update_refs)
                        .map(drop)
                },
            )?;
            Ok(action)
        })
    }

    /// Renames the tip `commit`, keeping its body; undoable.
    ///
    /// # Errors
    /// See [`Repo::reword_tip`].
    pub fn reword_tip(&self, id: u32, commit: &str, subject: &str) -> Result<Opened, Error> {
        let action = format!("Reword \"{subject}\"");
        self.write(id, &action, |repo, git| {
            repo.reword_tip(git, commit, subject)
        })
    }

    /// Folds `commit` into its parent or drops it, at once; undoable.
    ///
    /// # Errors
    /// See [`Repo::quick_steps`] and [`Repo::run_plan`].
    pub fn quick_edit(&self, id: u32, commit: &str, action: Action) -> Result<Opened, Error> {
        self.write_with(id, "Edit history", |open, git| {
            let (base, steps) = open.repo.quick_steps(git, commit, action)?;
            let subject = open.repo.subject(git, commit)?;
            let label = match action {
                Action::Fixup => format!("Fixup \"{subject}\" into its parent"),
                _ => format!("Drop \"{subject}\""),
            };
            let paths = open.repo.rebase_paths(git, &base)?;
            OpLog::for_repo(&open.repo).record_destructive(
                &open.repo,
                git,
                &label,
                &paths,
                || {
                    open.repo
                        .run_plan(git, &base, &base, &steps, false)
                        .map(drop)
                },
            )?;
            Ok(label)
        })
    }

    /// The op log of repo `id`, newest first.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or [`Error::Read`] when the log can't be read.
    pub fn op_log(&self, id: u32) -> Result<Vec<OpEntry>, Error> {
        let open = self.get(id)?;
        let status = self.repo_status(id)?;
        OpLog::for_repo(&open.repo).listed(&open.repo, &status)
    }

    /// Returns the repo to how it was just before entry `entry_id`, by undoing
    /// it and everything after it, one by one, once every step is known to work.
    /// Redo still walks forward again.
    ///
    /// # Errors
    /// [`Error::Refused`] when the entry is unknown or already undone, or the repo
    /// changed since in a way a step would lose (then nothing moves).
    pub fn restore_to(&self, id: u32, entry_id: u64) -> Result<Reverted, Error> {
        let action = self.exclusive(id, "Restore", |open, git| {
            OpLog::for_repo(&open.repo).undo_to(&open.repo, git, entry_id)
        })?;
        self.clear_drafts(id);
        Ok(Reverted {
            opened: self.refresh(id)?,
            action,
            proposal_id: None,
        })
    }

    /// Puts back the files a destructive entry (a discard) changed, as a new
    /// undoable action; later actions stay.
    ///
    /// # Errors
    /// [`Error::Refused`] when the entry changed no files, or a write error.
    pub fn restore_files(&self, id: u32, entry_id: u64) -> Result<Opened, Error> {
        let res = self.write_with(id, "Restore files", |open, git| {
            let log = OpLog::for_repo(&open.repo);
            let entry = log
                .entry(entry_id)?
                .ok_or_else(|| Error::Refused(format!("op-log entry {entry_id} is gone")))?;
            let action = format!("Restore files from \"{}\"", entry.action);
            log.record_destructive(&open.repo, git, &action, &entry.paths, || {
                log.restore_entry_files(&open.repo, git, entry_id)
            })?;
            Ok(action)
        });
        if res.is_ok() {
            self.clear_drafts(id);
        }
        res
    }

    /// Undoes the newest recorded action.
    ///
    /// # Errors
    /// See [`OpLog::undo`].
    pub fn undo(&self, id: u32) -> Result<Reverted, Error> {
        self.step(id, "Undo", OpLog::undo_detailed)
    }

    /// Redoes the oldest undone action.
    ///
    /// # Errors
    /// See [`OpLog::redo`].
    pub fn redo(&self, id: u32) -> Result<Reverted, Error> {
        self.step(id, "Redo", OpLog::redo_detailed)
    }

    fn step(
        &self,
        id: u32,
        title: &str,
        step: impl FnOnce(&OpLog, &Repo, &GitCli) -> Result<Stepped, Error>,
    ) -> Result<Reverted, Error> {
        let stepped = self.exclusive_job(id, title, false, |open, git| {
            let stepped = step(&OpLog::for_repo(&open.repo), &open.repo, git)?;
            let touched = if stepped.files {
                Touched::Unknown
            } else {
                Touched::Index { restored: true }
            };
            Ok((stepped, touched))
        })?;
        self.clear_drafts(id);
        Ok(Reverted {
            opened: self.refresh(id)?,
            action: stepped.action,
            proposal_id: stepped.proposal_id,
        })
    }

    /// Commits or amends with `message` and `options`; undoable with Ctrl+Z.
    ///
    /// # Errors
    /// [`Error::UndoesCommits`] when it would and `options` don't say so, or see
    /// [`Repo::commit_with`].
    pub fn commit_with(
        &self,
        id: u32,
        message: &str,
        options: CommitOptions,
    ) -> Result<Opened, Error> {
        let action = if options.amend {
            label_amend(message)
        } else {
            label_commit(message)
        };
        self.write_index(id, &action, |repo, git| {
            if !options.undo_commits {
                let undone = repo.commits_undone(git, options.amend)?;
                if !undone.is_empty() {
                    return Err(Error::UndoesCommits(undone));
                }
            }
            repo.commit_with(git, message, &options)
        })
    }

    /// Staged files going back to an older version. See [`Repo::staged_reversions`].
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Read`].
    pub fn staged_reversions(&self, id: u32) -> Result<Vec<Reversion>, Error> {
        let open = self.get(id)?;
        let status = self.read_status_cached(&open, &open.repo)?;
        open.repo.staged_reversions(&status)
    }

    /// Resets the current branch to `target` (`soft`, `mixed`, or `hard`).
    /// Hard reset snapshots dirty/changed work-tree files so Ctrl+Z undoes it.
    ///
    /// # Errors
    /// See [`Repo::reset`].
    pub fn reset(&self, id: u32, target: &str, mode: ResetMode) -> Result<Opened, Error> {
        let short = short_ref(target);
        let kind = match mode {
            ResetMode::Soft => "soft",
            ResetMode::Mixed => "mixed",
            ResetMode::Hard => "hard",
        };
        let action = format!("Reset ({kind}) to {short}");
        let res = if mode == ResetMode::Hard {
            self.write_destructive_with(
                id,
                &action,
                |repo, git| repo.reset_hard_paths(git, target),
                |repo, git| repo.reset(git, target, mode),
            )
        } else {
            self.write(id, &action, |repo, git| repo.reset(git, target, mode))
        };
        if res.is_ok() {
            self.clear_drafts(id);
        }
        res
    }

    /// Line counts of commit `commit`'s files in repo `id`.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Read`] for an unknown commit, or git failures.
    pub fn commit_stats(
        &self,
        id: u32,
        commit: &str,
    ) -> Result<Vec<crate::change_stats::FileStat>, Error> {
        let open = self.get(id)?;
        crate::change_stats::commit_stats(&*self.git()?, &open.repo, commit)
    }

    /// Line counts of `stash@{index}`'s files in repo `id`.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Refused`] for an unknown stash, or git failures.
    pub fn stash_stats(
        &self,
        id: u32,
        index: usize,
    ) -> Result<Vec<crate::change_stats::FileStat>, Error> {
        let open = self.get(id)?;
        crate::change_stats::stash_stats(&*self.git()?, &open.repo, index)
    }

    /// Lists recent commits touching `path` (following renames).
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Command`].
    pub fn file_history(
        &self,
        id: u32,
        path: &str,
        limit: Option<usize>,
    ) -> Result<Vec<FileCommit>, Error> {
        let open = self.get(id)?;
        open.repo
            .file_history(&*self.git()?, path, limit.unwrap_or(200))
    }

    /// Returns line-by-line blame annotations for `path` at `rev` (or worktree HEAD).
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Command`].
    pub fn blame_file(
        &self,
        id: u32,
        path: &str,
        rev: Option<&str>,
    ) -> Result<Vec<BlameLine>, Error> {
        let open = self.get(id)?;
        open.repo.blame_file(&*self.git()?, path, rev)
    }

    /// Returns op log entry counts, byte footprint, and prunable summary for repo `id`.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Read`].
    pub fn op_log_stats(&self, id: u32) -> Result<OpLogStats, Error> {
        let open = self.get(id)?;
        OpLog::for_repo(&open.repo).stats(&open.repo)
    }

    /// Prunes op log entries older than 30 days beyond the most recent 2,000 entries.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Read`].
    pub fn op_log_prune(&self, id: u32) -> Result<OpLogStats, Error> {
        self.exclusive_no_files(id, "Prune the op log", |open, git| {
            OpLog::for_repo(&open.repo).prune_now(&open.repo, git, KEEP_ENTRIES, KEEP_SECONDS)
        })
    }

    /// Lists recent git reflog entries on HEAD (commits made inside or outside gitgud).
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Command`].
    pub fn outside_reflog(&self, id: u32, limit: Option<usize>) -> Result<Vec<ReflogEntry>, Error> {
        let open = self.get(id)?;
        open.repo
            .outside_reflog(&*self.git()?, limit.unwrap_or(100))
    }

    /// Commits still reachable from `upstream` that are no longer ancestors of `HEAD` after a rewrite.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Read`].
    pub fn stale_origin_commits(&self, id: u32, upstream: &str) -> Result<Vec<String>, Error> {
        let open = self.get(id)?;
        open.repo.commits_only_in(upstream, "HEAD", 200)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_newer_plan_preview_stops_the_one_before() {
        let repo = crate::testing::TestRepo::init();
        repo.write("a.txt", "1\n").commit_all("one");
        repo.write("a.txt", "2\n").commit_all("two");
        let session = Session::default();
        let id = session.open(repo.path()).unwrap().id;
        let plan = session.history_plan(id, "HEAD").unwrap();
        let steps = [Step {
            id: plan.commits[0].id.clone(),
            action: Action::Reword,
            message: None,
        }];
        let older = Cancel::default();
        session.get(id).unwrap().slot.prediction.start(&older);
        session
            .plan_preview(id, &plan.base, &plan.base, &steps)
            .unwrap();
        assert!(older.is_cancelled());
    }
}
