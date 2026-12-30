use serde::Serialize;

use super::history::short_ref;
use super::{Opened, Session};
use crate::integrity::{UnityIntegrityIssue, check_repo_unity_integrity};
use crate::merge::{MergeState, Side};
use crate::oplog::OpLog;
use crate::rebase::{RebaseState, RebaseStep};
use crate::repo::Error;
use crate::sequencer::{SequencerKind, SequencerState, SequencerStep};
use crate::smart_merge::remerge_unity_files;
use crate::unity::UnityInfo;
use crate::unity_merge::{self, MergeCheck, MergeOffer, PropertyMerge, RowPick};

/// The refreshed repo after a Smart Merge run, and the setup it ran with.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Remerged {
    pub opened: Opened,
    pub unity: UnityInfo,
}

impl Session {
    /// Merges `branch` into the current branch. Clean merges commit; conflicted
    /// ones stop (see [`Session::merge_state`]). Undoable either way.
    ///
    /// # Errors
    /// [`Error::Refused`] while a merge is in progress, or git's error.
    pub fn merge(&self, id: u32, branch: &str) -> Result<Opened, Error> {
        let action = format!("Merge {branch}");
        self.write_destructive_with(
            id,
            &action,
            |repo, git| repo.merge_paths(git, branch),
            |repo, git| repo.merge(git, branch).map(drop),
        )
    }

    /// The merge in progress in repo `id`, if any.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or a read error.
    pub fn merge_state(&self, id: u32) -> Result<Option<MergeState>, Error> {
        self.get(id)?.repo.merge_state()
    }

    /// Resolves conflicted `path` with `content`, recorded as `how` ("use both"...).
    ///
    /// # Errors
    /// A write error; then the file stays conflicted.
    pub fn resolve_with(
        &self,
        id: u32,
        path: &str,
        content: &str,
        how: &str,
    ) -> Result<Opened, Error> {
        let action = format!("Resolve {path} ({how})");
        let paths = [path.to_owned()];
        let res = self.write_destructive(id, &action, &paths, |repo, git| {
            repo.resolve_with(git, path, content)?;
            repo.note_resolved(path, how)
        });
        if res.is_ok()
            && let Ok(open) = self.get(id)
        {
            unity_merge::set_draft(&open.repo, path, None);
        }
        res
    }

    /// Resolves conflicted `path` by keeping one side whole.
    ///
    /// # Errors
    /// A write error; then the file stays conflicted.
    pub fn resolve_side(&self, id: u32, path: &str, side: Side) -> Result<Opened, Error> {
        let which = match side {
            Side::Yours => "keep yours",
            Side::Theirs => "keep theirs",
        };
        let action = format!("Resolve {path} ({which})");
        let paths = [path.to_owned()];
        let res = self.write_destructive(id, &action, &paths, |repo, git| {
            repo.resolve_side(git, path, side)?;
            repo.note_resolved(path, which)
        });
        if res.is_ok()
            && let Ok(open) = self.get(id)
        {
            unity_merge::set_draft(&open.repo, path, None);
        }
        res
    }

    /// Aborts the merge in progress; undoable like any discard.
    ///
    /// # Errors
    /// git's error.
    pub fn merge_abort(&self, id: u32) -> Result<Opened, Error> {
        let res = self.write_destructive_with(
            id,
            "Abort merge",
            |repo, git| repo.with_tracked_changes(repo.merge_paths(git, "MERGE_HEAD")?),
            |repo, git| repo.merge_abort(git),
        );
        if res.is_ok()
            && let Ok(open) = self.get(id)
        {
            open.repo.clear_drafts();
        }
        res
    }

    pub(super) fn clear_drafts(&self, id: u32) {
        if let Ok(open) = self.get(id) {
            open.repo.clear_drafts();
        }
    }

    /// Commits the resolved merge.
    ///
    /// # Errors
    /// [`Error::Refused`] while files are conflicted, or git's error (a hook).
    pub fn merge_commit(&self, id: u32, message: &str) -> Result<Opened, Error> {
        let res = self.write(id, "Commit merge", |repo, git| {
            repo.merge_commit(git, message)
        });
        if res.is_ok() {
            self.clear_drafts(id);
        }
        res
    }

    /// Rebases the current branch onto `onto`; stops on conflicts. Undoable.
    ///
    /// # Errors
    /// [`Error::Refused`] while another operation is in progress, or git's error.
    pub fn rebase(&self, id: u32, onto: &str) -> Result<Opened, Error> {
        let action = format!("Rebase onto {onto}");
        let res = self.write_destructive_with(
            id,
            &action,
            |repo, git| repo.rebase_paths(git, onto),
            |repo, git| repo.rebase(git, onto).map(drop),
        );
        if res.is_ok() {
            self.clear_drafts(id);
        }
        res
    }

    /// The rebase in progress in repo `id`, if any.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or a read error.
    pub fn rebase_state(&self, id: u32) -> Result<Option<RebaseState>, Error> {
        self.get(id)?.repo.rebase_state()
    }

    /// Continues, skips the current commit of, or aborts the rebase in progress.
    ///
    /// # Errors
    /// [`Error::Refused`] while files are conflicted (continue), or git's error.
    pub fn rebase_step(&self, id: u32, step: RebaseStep) -> Result<Opened, Error> {
        let action = match step {
            RebaseStep::Continue => "Continue rebase",
            RebaseStep::Skip => "Skip commit in rebase",
            RebaseStep::Abort => "Abort rebase",
        };
        let res = self.write_with(id, action, |open, git| {
            let repo = &open.repo;
            let paths = repo.with_tracked_changes(repo.rebase_paths_in_progress(git)?)?;
            let log = OpLog::for_repo(repo);
            match step {
                RebaseStep::Continue => log.record_continue(repo, git, action, &paths, || {
                    repo.rebase_continue(git).map(drop)
                })?,
                RebaseStep::Skip => log.record_destructive(repo, git, action, &paths, || {
                    repo.rebase_skip(git).map(drop)
                })?,
                RebaseStep::Abort => {
                    log.record_destructive(repo, git, action, &paths, || repo.rebase_abort(git))?
                }
            }
            Ok(action)
        });
        if res.is_ok() {
            self.clear_drafts(id);
        }
        res
    }

    /// Cherry-picks `commit` onto HEAD; stops on conflicts. Undoable with Ctrl+Z.
    ///
    /// # Errors
    /// See [`Repo::cherry_pick`].
    pub fn cherry_pick(&self, id: u32, commit: &str) -> Result<Opened, Error> {
        let short = short_ref(commit);
        let action = format!("Cherry-pick {short}");
        let res = self.write_destructive_with(
            id,
            &action,
            |repo, git| repo.sequencer_paths(git, commit),
            |repo, git| repo.cherry_pick(git, commit).map(drop),
        );
        if res.is_ok() {
            self.clear_drafts(id);
        }
        res
    }

    /// Reverts `commit` onto HEAD; stops on conflicts. Undoable with Ctrl+Z.
    ///
    /// # Errors
    /// See [`Repo::revert_commit`].
    pub fn revert_commit(&self, id: u32, commit: &str) -> Result<Opened, Error> {
        let short = short_ref(commit);
        let action = format!("Revert {short}");
        let res = self.write_destructive_with(
            id,
            &action,
            |repo, git| repo.sequencer_paths(git, commit),
            |repo, git| repo.revert_commit(git, commit).map(drop),
        );
        if res.is_ok() {
            self.clear_drafts(id);
        }
        res
    }

    /// The cherry-pick or revert stopped on conflicts in repo `id`, if any.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or a read error.
    pub fn sequencer_state(&self, id: u32) -> Result<Option<SequencerState>, Error> {
        self.get(id)?.repo.sequencer_state()
    }

    /// Continues or aborts the cherry-pick or revert in progress. Undoable.
    ///
    /// # Errors
    /// See [`Repo::sequencer_step`].
    pub fn sequencer_step(&self, id: u32, step: SequencerStep) -> Result<Opened, Error> {
        let res = self.write_with(id, "Continue", |open, git| {
            let (kind, oid) = open
                .repo
                .sequencer_head()?
                .ok_or_else(|| Error::Refused("no cherry-pick or revert is in progress".into()))?;
            let paths = open
                .repo
                .with_tracked_changes(open.repo.sequencer_paths(git, &oid)?)?;
            let action = match (kind, step) {
                (SequencerKind::CherryPick, SequencerStep::Continue) => "Continue cherry-pick",
                (SequencerKind::CherryPick, SequencerStep::Abort) => "Abort cherry-pick",
                (SequencerKind::Revert, SequencerStep::Continue) => "Continue revert",
                (SequencerKind::Revert, SequencerStep::Abort) => "Abort revert",
            };
            let log = OpLog::for_repo(&open.repo);
            let run = || open.repo.sequencer_step(git, step);
            match step {
                SequencerStep::Continue => {
                    log.record_continue(&open.repo, git, action, &paths, run)?;
                }
                SequencerStep::Abort => {
                    log.record_destructive(&open.repo, git, action, &paths, run)?;
                }
            }
            Ok(action)
        });
        if res.is_ok() {
            self.clear_drafts(id);
        }
        res
    }

    /// Sets up Unity Smart Merge (with `tool_path`, else the one found), then runs it as
    /// [`Session::unity_remerge_conflicts`].
    ///
    /// # Errors
    /// No merge tool found, or as [`Session::unity_remerge_conflicts`].
    pub fn unity_setup_and_remerge(
        &self,
        id: u32,
        tool_path: Option<&str>,
    ) -> Result<Remerged, Error> {
        let unity = self.unity_configure_smart_merge(id, tool_path)?;
        let opened = self.unity_remerge_conflicts(id)?;
        Ok(Remerged { opened, unity })
    }

    /// Re-runs Unity Smart Merge over conflicted Unity YAML files; undoable via Ctrl+Z.
    ///
    /// # Errors
    /// See [`Repo::remerge_unity_files`].
    pub fn unity_remerge_conflicts(&self, id: u32) -> Result<Opened, Error> {
        self.write_destructive_with(
            id,
            "Run Unity Smart Merge",
            |repo, _| repo.conflicted_paths(),
            |repo, git| remerge_unity_files(repo, git).map(drop),
        )
    }

    /// Confirms or unconfirms Unity Smart Merge property changes on `path`; undoable via Ctrl+Z.
    ///
    /// # Errors
    /// See [`Repo::confirm_unity_verify`].
    pub fn unity_confirm_verify(
        &self,
        id: u32,
        path: &str,
        file_id: Option<&str>,
        property: Option<&str>,
        confirmed: bool,
    ) -> Result<Opened, Error> {
        let action = if confirmed {
            format!("Verify Smart Merge in {path}")
        } else {
            format!("Unconfirm Smart Merge in {path}")
        };
        self.write(id, &action, |repo, _| {
            repo.confirm_unity_verify(path, file_id, property, confirmed)
        })
    }

    /// Whether conflicted `path` can be merged by property, and what that would do (R9).
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or a read failure.
    pub fn property_merge_offer(&self, id: u32, path: &str) -> Result<MergeOffer, Error> {
        unity_merge::offer(&self.get(id)?.repo, path)
    }

    /// Every change in conflicted Unity YAML `path`, clashes first (R9's table).
    ///
    /// # Errors
    /// [`Error::Refused`] when it can't be merged by property.
    pub fn property_merge(&self, id: u32, path: &str) -> Result<PropertyMerge, Error> {
        unity_merge::conflict_merge(&self.get(id)?.repo, path)
    }

    /// Clashes left and integrity issues of `path` merged with `picks`, nothing written.
    ///
    /// # Errors
    /// [`Error::Refused`] when it can't be merged by property or a pick is stale.
    pub fn property_merge_check(
        &self,
        id: u32,
        path: &str,
        picks: &[RowPick],
    ) -> Result<MergeCheck, Error> {
        let (merged, _) = unity_merge::conflict_merged(&self.get(id)?.repo, path, picks)?;
        Ok(MergeCheck {
            unresolved: merged.unresolved,
            issues: merged.issues,
        })
    }

    /// Keeps `path` merged with `picks` as its draft, which the 3D previews read as
    /// `Version::Draft` (R9's result pane); nothing written.
    ///
    /// # Errors
    /// [`Error::Refused`] when it can't be merged by property or a pick is stale.
    pub fn property_merge_draft(
        &self,
        id: u32,
        path: &str,
        picks: &[RowPick],
    ) -> Result<MergeCheck, Error> {
        unity_merge::draft_merge(&self.get(id)?.repo, path, picks)
    }

    /// Writes `path` merged with `picks` and stages it (git's LFS filter stores it); undoable.
    ///
    /// # Errors
    /// [`Error::Refused`] while a clash has no pick, or a write failure.
    pub fn resolve_property_merge(
        &self,
        id: u32,
        path: &str,
        picks: &[RowPick],
    ) -> Result<Opened, Error> {
        self.write_with(id, &format!("Merge {path} by property"), |open, git| {
            let repo = &open.repo;
            let (merged, lfs) = unity_merge::conflict_merged(repo, path, picks)?;
            if merged.unresolved > 0 {
                return Err(Error::Refused(format!(
                    "{path}: {} clash{} still need{} a pick",
                    merged.unresolved,
                    if merged.unresolved == 1 { "" } else { "es" },
                    if merged.unresolved == 1 { "s" } else { "" },
                )));
            }
            let action = format!("Resolve {path} (merged by property)");
            let paths = [path.to_owned()];
            OpLog::for_repo(repo).record_destructive(repo, git, &action, &paths, || {
                if lfs {
                    repo.resolve_with_worktree(git, path, &merged.text)?;
                } else {
                    repo.resolve_with(git, path, &merged.text)?;
                }
                repo.note_resolved(path, "merged by property")
            })?;
            unity_merge::set_draft(repo, path, None);
            Ok(action)
        })
    }

    /// Runs post-merge Unity YAML integrity verification over `paths` in repo `id`.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`].
    pub fn unity_post_merge_check(
        &self,
        id: u32,
        paths: &[String],
    ) -> Result<Vec<UnityIntegrityIssue>, Error> {
        let open = self.get(id)?;
        Ok(check_repo_unity_integrity(&open.repo, paths))
    }
}
