mod branch_config;
mod drift;
mod half_done;
mod lfs_usage;
mod pending;
mod restore;
mod retention;
mod state;

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::cli::GitCli;
use crate::clock::now_secs;
use crate::index_copy::read_index_copy;
use crate::oplog_files::{OpLogFiles, is_packed, paths_name};
use crate::paths::read_present;
use crate::proposals::Review;
use crate::repo::{Error, Repo, read_err};
use crate::snapshot::Snapshots;
use crate::worktree::in_use_by;
pub use drift::{Drift, DriftChange};
use drift::{Step, edited};
use half_done::{LeftBehind, left_behind, left_changed, patiently, unchecked, unknown_to_git};
use restore::{
    IndexLock, blob_in, changed, move_refs, place_refs, put_back, restore_files, restore_stash_log,
};
pub use retention::{KEEP_ENTRIES, KEEP_SECONDS};
use retention::{kept_for_sync, kept_snapshot_trees};
pub use state::index_entries;
use state::{State, branches_to_move, index_changes};

/// Tiny cached summary of [`OpLog`]'s current undo/redo labels, invalidated by `log.json` length/mtime.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct HeadSummary {
    log_len: u64,
    log_mtime_ns: u128,
    undo: Option<String>,
    redo: Option<String>,
}

/// The per-repo undo log for actions that move refs or the index (spec §3.3):
/// before and after each action it keeps HEAD, the branch tip and a copy of the
/// `.git/index` file. No git process runs to record an entry.
pub struct OpLog {
    files: OpLogFiles,
    git_dir: PathBuf,
}

/// What an action can rewrite in the work tree.
#[derive(Clone, Copy)]
enum Touches<'a> {
    NoFiles,
    Files(&'a [String]),
    /// Commit hooks may change them too.
    FilesOrHooks(&'a [String]),
    /// The files of the proposal with this id.
    Proposal(&'a [String], &'a str),
}

impl<'a> Touches<'a> {
    fn paths(self) -> Option<&'a [String]> {
        match self {
            Self::NoFiles => None,
            Self::Files(paths) | Self::FilesOrHooks(paths) | Self::Proposal(paths, _) => {
                Some(paths)
            }
        }
    }
}

/// How an action ended once [`OpLog::settle`] looked at the work tree.
enum Settled<T> {
    Stays(Result<T, Error>),
    TakenBack(Error),
}

/// One recorded action, newest last.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub id: u64,
    /// Seconds since the Unix epoch.
    pub time: i64,
    /// What the user did, e.g. `Stage a.txt`.
    pub action: String,
    /// Undone entries can be redone until a new action is recorded.
    pub undone: bool,
    /// Work-tree paths a destructive action changed; undo restores exactly these.
    /// `log.json` leaves them out of packed entries: see [`OpLog::paths_of`].
    #[serde(default)]
    pub paths: Vec<String>,
    before: State,
    after: State,
}

/// What the op-log panel shows of an entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct OpEntry {
    pub id: u64,
    pub time: i64,
    pub action: String,
    pub undone: bool,
    /// Files a destructive action changed, which "Restore these files" puts back.
    pub paths: Vec<String>,
    /// It moved HEAD too, which "Restore these files" leaves where it is.
    pub moved_head: bool,
    /// What happened to the repo between it and the next action, or since.
    pub drift: Option<Drift>,
    /// Undoing can get to it: nothing happened since that the log didn't see.
    pub reachable: bool,
}

/// What an undo or redo did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stepped {
    /// The label of the action undone or redone.
    pub action: String,
    /// The approved proposal, when the action was approving one.
    pub proposal_id: Option<String>,
    /// Whether it may have written work-tree files.
    pub files: bool,
}

/// Disk footprint and prunable count of a repository's op log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct OpLogStats {
    pub entry_count: usize,
    pub total_bytes: u64,
    pub prunable_count: usize,
    pub reclaimable_bytes: u64,
}

impl From<&Entry> for OpEntry {
    fn from(e: &Entry) -> Self {
        Self {
            id: e.id,
            time: e.time,
            action: e.action.clone(),
            undone: e.undone,
            paths: e.paths.clone(),
            moved_head: e.before.head != e.after.head,
            drift: None,
            reachable: true,
        }
    }
}

impl Entry {
    /// Whether its index copies are compressed and its paths in a file of their own.
    /// An older gitgud can't read such a copy, so it refuses to undo the entry
    /// before anything moves.
    fn is_packed(&self) -> bool {
        [&self.before.index, &self.after.index]
            .into_iter()
            .all(|name| name.as_deref().is_some_and(is_packed))
    }

    /// The names of its files in the op-log folder.
    fn files(&self) -> impl Iterator<Item = String> {
        let paths = self.before.worktree.is_some() && self.is_packed();
        self.before
            .index
            .iter()
            .chain(&self.after.index)
            .cloned()
            .chain(paths.then(|| paths_name(self.id, self.time)))
    }

    /// Forgets the branches and the stash the action left where they were.
    fn keep_what_moved(&mut self) {
        let (before, after) = (&mut self.before, &mut self.after);
        prune_unchanged_branches(&mut before.branches, &mut after.branches);
        branch_config::prune_kept_branches(before, after);
        if before.stash_ref == after.stash_ref && before.stash_log == after.stash_log {
            for s in [before, after] {
                (s.stash_ref, s.stash_log) = (None, None);
            }
        }
    }
}

impl OpLog {
    pub fn for_repo(repo: &Repo) -> Self {
        let git_dir = repo.gix().git_dir().to_owned();
        Self {
            files: OpLogFiles::new(git_dir.join("gitgud").join("oplog")),
            git_dir,
        }
    }

    /// Runs `op` and records it as `action`, if it succeeds.
    ///
    /// # Errors
    /// `op`'s error (nothing is recorded), or [`Error::Read`] when the op-log
    /// folder can't be written.
    pub fn record<T>(
        &self,
        repo: &Repo,
        git: &GitCli,
        action: &str,
        op: impl FnOnce() -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.record_inner(repo, git, action, Touches::NoFiles, op)
    }

    /// As [`OpLog::record`], for an action that can lose work-tree content in
    /// `paths` (discard, ...): the work tree is snapshotted before and after, so
    /// undo can put those files back. One that stops halfway is taken back at once.
    ///
    /// # Errors
    /// As [`OpLog::record`], a snapshot's git error, or [`Error::Refused`] when another
    /// program holds one of `paths` (then `op` doesn't run, or is taken back).
    pub fn record_destructive<T>(
        &self,
        repo: &Repo,
        git: &GitCli,
        action: &str,
        paths: &[String],
        op: impl FnOnce() -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.record_inner(repo, git, action, Touches::Files(paths), op)
    }

    /// As [`OpLog::record_destructive`], for continuing a rebase, cherry-pick or revert: files
    /// a commit hook changed while refusing the commit stay, to be staged.
    ///
    /// # Errors
    /// As [`OpLog::record_destructive`].
    pub fn record_continue<T>(
        &self,
        repo: &Repo,
        git: &GitCli,
        action: &str,
        paths: &[String],
        op: impl FnOnce() -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.record_inner(repo, git, action, Touches::FilesOrHooks(paths), op)
    }

    /// As [`OpLog::record_destructive`], for approving the proposal `proposal_id`: undo puts it
    /// back under review.
    ///
    /// # Errors
    /// As [`OpLog::record_destructive`], or [`Error::Refused`] for an unknown proposal.
    pub fn record_approval<T>(
        &self,
        repo: &Repo,
        git: &GitCli,
        action: &str,
        paths: &[String],
        proposal_id: &str,
        op: impl FnOnce() -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.record_inner(repo, git, action, Touches::Proposal(paths, proposal_id), op)
    }

    fn record_inner<T>(
        &self,
        repo: &Repo,
        git: &GitCli,
        action: &str,
        touches: Touches,
        op: impl FnOnce() -> Result<T, Error>,
    ) -> Result<T, Error> {
        crate::jobs::name_write(action);
        let _one_gitgud = self.lock()?;
        self.recover_locked(repo, git)?;
        let recorded = self.record_locked(repo, git, action, touches, op);
        self.finish();
        recorded
    }

    fn record_locked<T>(
        &self,
        repo: &Repo,
        git: &GitCli,
        action: &str,
        touches: Touches,
        op: impl FnOnce() -> Result<T, Error>,
    ) -> Result<T, Error> {
        let destructive = touches.paths();
        // An abort resets more files than it rewrites: those are only checked afterwards.
        if let Some(paths) = destructive
            && repo.ensure_idle().is_ok()
        {
            repo.ensure_replaceable(paths, &lowercase_first(action))?;
        }
        // Undone entries are dropped by a new action, but only once the log that
        // forgets them is saved: an action that fails leaves redo as it was.
        let (undone, entries) = self.load_split()?;
        let id = next_id(entries.iter().chain(&undone));
        let review = match touches {
            Touches::Proposal(_, id) => Some(Review::of(repo, id)?),
            _ => None,
        };
        let mut before = self.capture(repo, destructive.map(|paths| (git, paths)))?;
        before.review = review;
        let listed = destructive.unwrap_or_default();
        self.begin(id, action.to_owned(), listed, before.clone())?;
        let value = op();
        let looked = patiently(|| self.look_after(repo, git, &before, destructive, value.is_err()));
        let (paths, saved, after) = match looked {
            Ok(looked) => looked,
            Err(look) => {
                self.remove_unnamed(before.index, entries.iter().chain(&undone));
                let Some(paths) = destructive else {
                    return value.and(Err(look));
                };
                return Err(unchecked(repo, action, paths, value.err(), &look));
            }
        };
        let hash_kind = repo.gix().object_hash();
        // A failed action that changed nothing isn't worth an entry; one that changed
        // something and stays is, so Ctrl+Z can take back what it did.
        if value.is_err() && self.same_state(&before, &after, hash_kind)? {
            let copies = before.index.into_iter().chain(after.index);
            self.remove_unnamed(copies, entries.iter().chain(&undone));
            return value;
        }
        let mut entry = Entry {
            id,
            time: now_secs(),
            action: action.to_owned(),
            undone: false,
            paths,
            before,
            after,
        };
        entry.keep_what_moved();
        let value = match self.settle(repo, git, &mut entry, touches, saved, value) {
            Settled::Stays(value) => value,
            Settled::TakenBack(error) => {
                self.remove_unnamed(entry.files(), entries.iter().chain(&undone));
                return Err(error);
            }
        };
        if value.is_err() {
            entry.action = format!("{action} (failed)");
        }
        self.append(repo, git, entry, entries, undone)?;
        value
    }

    /// Saves the log with `entry` after `entries`, without the `undone` ones.
    fn append(
        &self,
        repo: &Repo,
        git: &GitCli,
        mut entry: Entry,
        mut entries: Vec<Entry>,
        undone: Vec<Entry>,
    ) -> Result<(), Error> {
        let id = entry.id;
        let saved = self.split_paths(&mut entry).and_then(|()| {
            entries.push(entry);
            let pruned = self.prune_collect(&mut entries);
            self.save(&entries).map(|()| pruned)
        });
        let pruned = match saved {
            Ok(pruned) => pruned,
            Err(err) => {
                if let Some(last) = entries.pop_if(|e| e.id == id) {
                    self.remove_unnamed(last.files(), entries.iter().chain(&undone));
                }
                return Err(err);
            }
        };
        let gone: Vec<Entry> = pruned.into_iter().chain(undone).collect();
        self.remove_unnamed(gone.iter().flat_map(Entry::files), &entries);
        // The action is done and recorded: leftovers only cost disk until the next clean-up.
        if !kept_snapshot_trees(&gone).is_empty()
            && let Err(e) = kept_for_sync(repo, &entries)
                .and_then(|kept| Snapshots::sync_kept(repo, git, &kept))
        {
            eprintln!("gitgud: can't drop old undo snapshots: {e}");
        }
        Ok(())
    }

    /// Takes `entry` back at once when its action stopped halfway, whatever git said: some
    /// files would be at one version and some at the other, ready to be committed. Left as
    /// it is when something else `saved` one of the files meanwhile.
    fn settle<T>(
        &self,
        repo: &Repo,
        git: &GitCli,
        entry: &mut Entry,
        touches: Touches,
        mut saved: Option<String>,
        value: Result<T, Error>,
    ) -> Settled<T> {
        let error = match value {
            Ok(value) => match self
                .tracked_in_progress(repo, &entry.before)
                .and_then(|tracked| {
                    left_behind(repo, &entry.before, &entry.after, &entry.paths, &tracked)
                }) {
                Ok(Some(LeftBehind { path, saved: other })) => {
                    saved = other;
                    in_use_by(&lowercase_first(&entry.action), &path)
                }
                Ok(None) => return Settled::Stays(Ok(value)),
                Err(e) => return Settled::Stays(Err(e)),
            },
            Err(e) => match Self::stopped_halfway(repo, entry, touches) {
                Ok(true) => e,
                Ok(false) => return Settled::Stays(Err(e)),
                Err(check) => {
                    eprintln!("gitgud: can't tell what a failed action left: {check}");
                    return Settled::Stays(Err(e));
                }
            },
        };
        if let Some(path) = saved {
            return Settled::Stays(Err(Error::Refused(format!(
                "{error}\nIt stopped halfway, and was left there because {path} was saved meanwhile. Undo puts every file back, that one too"
            ))));
        }
        let back = self.take_back(repo, git, entry);
        entry.undone = false;
        match back {
            Ok(()) => Settled::TakenBack(error),
            Err(back) => Settled::Stays(Err(Error::Refused(format!(
                "{error}\nIt stopped halfway, and the files it changed couldn't all be put back: {back}"
            )))),
        }
    }

    /// The files `state`'s index has, conflicted ones too, if a merge, rebase... was in progress.
    fn tracked_in_progress(&self, repo: &Repo, state: &State) -> Result<HashSet<String>, Error> {
        match &state.index {
            Some(name) if state.in_progress() => {
                let entries =
                    index_entries(&self.files.read_index(name)?, repo.gix().object_hash())?;
                Ok(entries.into_iter().map(|(path, ..)| path).collect())
            }
            _ => Ok(HashSet::new()),
        }
    }

    /// Undoes `entry` right after its action, waiting for files held for a moment only. When it
    /// can't, `entry` holds what is left to undo.
    fn take_back(&self, repo: &Repo, git: &GitCli, entry: &mut Entry) -> Result<(), Error> {
        let paths = entry.paths.clone();
        let back = self
            .split_paths(entry)
            .and_then(|()| self.step_back(repo, git, entry));
        entry.paths = paths;
        if back.is_err() && entry.undone {
            // The refs and the index are back: only files are left.
            match Snapshots::for_repo(repo).take_scoped(repo, git, &entry.paths) {
                Ok(tree) => {
                    entry.after = State {
                        worktree: Some(tree),
                        review: entry.after.review.take(),
                        ..entry.before.clone()
                    };
                }
                Err(e) => eprintln!("gitgud: can't tell what \"{}\" left: {e}", entry.action),
            }
        }
        back
    }

    fn step_back(&self, repo: &Repo, git: &GitCli, entry: &mut Entry) -> Result<(), Error> {
        patiently(|| {
            if !entry.undone {
                let entries = std::slice::from_mut(&mut *entry);
                return self.step_entry(repo, git, entries, 0, true).map(drop);
            }
            // The refs and the index are back already, only files are missing.
            let Some(tree) = &entry.before.worktree else {
                return Ok(());
            };
            let paths = self.paths_of(entry)?;
            if let Some(path) = unknown_to_git(repo, git, &paths)? {
                return Err(Error::Refused(format!("{path} was saved meanwhile")));
            }
            put_back(repo, git, tree, &paths)
        })
    }

    /// Every path an action wrote, a file something else saved while it was failing, and
    /// where the repo is now.
    fn look_after(
        &self,
        repo: &Repo,
        git: &GitCli,
        before: &State,
        destructive: Option<&[String]>,
        failed: bool,
    ) -> Result<(Vec<String>, Option<String>, State), Error> {
        let mut paths = destructive.unwrap_or_default().to_vec();
        paths.extend(self.unlisted_paths(repo, before, &paths)?);
        let mut seen = HashSet::with_capacity(paths.len());
        paths.retain(|p| seen.insert(p.clone()));
        // Looked for first: the capture gives git whatever is on disk.
        let saved = if failed && !paths.is_empty() {
            unknown_to_git(repo, git, &paths)?
        } else {
            None
        };
        let mut after = self.capture(repo, destructive.map(|_| (git, paths.as_slice())))?;
        after.review = before.review.as_ref().map(|r| r.now(repo)).transpose()?;
        Ok((paths, saved, after))
    }

    /// Whether the failed `entry` left files git was in the middle of writing, rather than
    /// a place to go on from (a rebase stopped at a commit, a switch its hook complained about).
    fn stopped_halfway(repo: &Repo, entry: &Entry, touches: Touches) -> Result<bool, Error> {
        let (before, after) = (&entry.before, &entry.after);
        let still_there = before.head == after.head
            && before.branches == after.branches
            && before.merge == after.merge;
        match touches {
            Touches::NoFiles => Ok(false),
            Touches::Files(_) | Touches::Proposal(..) if still_there => Ok(true),
            Touches::FilesOrHooks(_) if still_there => Ok(false),
            _ => Ok(!left_changed(repo, before, after, &entry.paths)?.is_empty()),
        }
    }

    /// Whether nothing the op log tracks differs between `a` and `b`.
    fn same_state(&self, a: &State, b: &State, hash_kind: gix::hash::Kind) -> Result<bool, Error> {
        let index = |s: &State| match &s.index {
            Some(name) => index_entries(&self.files.read_index(name)?, hash_kind),
            None => Ok(Vec::new()),
        };
        Ok(a.head == b.head
            && a.branches == b.branches
            && a.stash_ref == b.stash_ref
            && a.stash_log == b.stash_log
            && a.merge == b.merge
            && a.rebasing == b.rebasing
            && a.worktree == b.worktree
            && a.review == b.review
            && (a.index == b.index || index(a)? == index(b)?))
    }

    /// Every entry, oldest first.
    ///
    /// # Errors
    /// [`Error::Read`] when the log can't be read.
    pub fn entries(&self) -> Result<Vec<Entry>, Error> {
        let mut entries = self.load()?;
        crate::sync::io_pool().install(|| {
            entries.par_iter_mut().for_each(|e| match self.paths_of(e) {
                Ok(paths) => e.paths = paths,
                // One lost list mustn't hide the rest of the log; restoring that entry says so.
                Err(err) => eprintln!("gitgud: {err}"),
            });
        });
        Ok(entries)
    }

    /// The entry `id`, with its paths, or `None` when it is gone.
    ///
    /// # Errors
    /// [`Error::Read`] when the log or the entry's paths can't be read.
    pub fn entry(&self, id: u64) -> Result<Option<Entry>, Error> {
        let Some(mut entry) = self.load()?.into_iter().find(|e| e.id == id) else {
            return Ok(None);
        };
        entry.paths = self.paths_of(&entry)?;
        Ok(Some(entry))
    }

    /// Puts back the files a destructive entry changed, as they were just before
    /// it, without undoing anything recorded after it.
    ///
    /// # Errors
    /// [`Error::Refused`] when the entry is unknown or changed no files.
    pub fn restore_entry_files(
        &self,
        repo: &Repo,
        git: &GitCli,
        entry_id: u64,
    ) -> Result<(), Error> {
        let entry = self
            .entry(entry_id)?
            .ok_or_else(|| Error::Refused(format!("op-log entry {entry_id} is gone")))?;
        match (&entry.before.worktree, entry.paths.is_empty()) {
            (Some(tree), false) => restore_files(repo, git, tree, &entry.paths),
            _ => Err(Error::Refused(format!(
                "\"{}\" changed no files to restore",
                entry.action
            ))),
        }
    }

    /// Puts the refs and index back to before the newest action that isn't undone.
    /// Returns that action's label.
    ///
    /// # Errors
    /// [`Error::Refused`] when there's nothing to undo, the repo changed outside
    /// gitgud since (then undoing could lose that change), or another git holds
    /// the index lock; [`Error::Command`] when git can't move a ref.
    pub fn undo(&self, repo: &Repo, git: &GitCli) -> Result<String, Error> {
        Ok(self.undo_detailed(repo, git)?.action)
    }

    /// As [`OpLog::undo`], saying more about what was undone.
    ///
    /// # Errors
    /// As [`OpLog::undo`].
    pub fn undo_detailed(&self, repo: &Repo, git: &GitCli) -> Result<Stepped, Error> {
        self.step(repo, git, true)
    }

    /// Returns the newest undo label and oldest redo label without loading `log.json` on cache hits.
    ///
    /// # Errors
    /// [`Error::Read`] when metadata or log files fail to read.
    pub fn undo_redo_labels(&self) -> Result<(Option<String>, Option<String>), Error> {
        let log_path = self.files.path("log.json");
        let Some((log_len, log_mtime_ns)) = log_stamp(&log_path)? else {
            return Ok((None, None));
        };
        let head_path = self.files.path("head.json");
        if let Ok(bytes) = fs::read(&head_path)
            && let Ok(head) = serde_json::from_slice::<HeadSummary>(&bytes)
            && head.log_len == log_len
            && head.log_mtime_ns == log_mtime_ns
        {
            return Ok((head.undo, head.redo));
        }
        let entries = self.load()?;
        let (undo, redo) = labels_for(&entries);
        let summary = HeadSummary {
            log_len,
            log_mtime_ns,
            undo: undo.clone(),
            redo: redo.clone(),
        };
        if let Ok(json) = serde_json::to_vec(&summary) {
            let _ = crate::atomic_file::write_atomic(&head_path, &json, false);
        }
        Ok((undo, redo))
    }

    /// Re-applies the oldest undone action. Returns its label.
    ///
    /// # Errors
    /// As [`OpLog::undo`].
    pub fn redo(&self, repo: &Repo, git: &GitCli) -> Result<String, Error> {
        Ok(self.redo_detailed(repo, git)?.action)
    }

    /// As [`OpLog::redo`], saying more about what was redone.
    ///
    /// # Errors
    /// As [`OpLog::undo`].
    pub fn redo_detailed(&self, repo: &Repo, git: &GitCli) -> Result<Stepped, Error> {
        self.step(repo, git, false)
    }

    /// Undoes `entry_id` and every newer active entry in order.
    ///
    /// # Errors
    /// [`Error::Refused`] if `entry_id` is missing or already undone, or, before anything
    /// moves, when the repo changed since in a way one of the steps would lose.
    pub fn undo_to(&self, repo: &Repo, git: &GitCli, entry_id: u64) -> Result<String, Error> {
        let _one_gitgud = self.lock()?;
        self.recover_locked(repo, git)?;
        let mut entries = self.load_packed()?;
        let target_idx = entries
            .iter()
            .position(|e| e.id == entry_id)
            .ok_or_else(|| Error::Refused(format!("op-log entry {entry_id} is gone")))?;
        if entries[target_idx].undone {
            return Err(Error::Refused(format!(
                "\"{}\" is already undone",
                entries[target_idx].action
            )));
        }
        let target_action = entries[target_idx].action.clone();
        // A single step looks for itself before it moves anything.
        if entries[target_idx + 1..].iter().any(|e| !e.undone) {
            self.ensure_reaches(repo, git, &entries, target_idx)?;
        }
        while let Some(pos) = entries.iter().rposition(|e| !e.undone) {
            if pos < target_idx {
                break;
            }
            self.step_and_save(repo, git, &mut entries, pos, true)?;
        }
        Ok(target_action)
    }

    /// Undoes (`undo`) or redoes one entry. Everything that can refuse runs before
    /// anything moves: the index lock is taken first and held until the index is
    /// written, and refs that can't all move go back, so a refusal changes nothing.
    fn step(&self, repo: &Repo, git: &GitCli, undo: bool) -> Result<Stepped, Error> {
        let _one_gitgud = self.lock()?;
        self.recover_locked(repo, git)?;
        let mut entries = self.load_packed()?;
        let found = if undo {
            entries.iter().rposition(|e| !e.undone)
        } else {
            entries.iter().position(|e| e.undone)
        };
        let verb = if undo { "undo" } else { "redo" };
        let pos = found.ok_or_else(|| Error::Refused(format!("nothing to {verb}")))?;
        let Entry { before, after, .. } = &entries[pos];
        let proposal_id = after
            .review
            .as_ref()
            .or(before.review.as_ref())
            .map(|r| r.id().to_owned());
        let files = before.worktree.is_some() || after.worktree.is_some();
        Ok(Stepped {
            action: self.step_and_save(repo, git, &mut entries, pos, undo)?,
            proposal_id,
            files,
        })
    }

    /// As [`OpLog::step_entry`], written down first as an action of its own: dying halfway
    /// leaves one to take back.
    fn step_and_save(
        &self,
        repo: &Repo,
        git: &GitCli,
        entries: &mut [Entry],
        pos: usize,
        undo: bool,
    ) -> Result<String, Error> {
        let entry = &entries[pos];
        let (verb, from) = if undo {
            ("Undo", &entry.after)
        } else {
            ("Redo", &entry.before)
        };
        let step_kind = Step::new(undo);
        let moved = branches_to_move(repo, entry)?;
        if let Some(drift) = self.drift(repo, &self.here(repo)?, entry, from, &moved, step_kind)? {
            return Err(step_kind.refuse(&drift));
        }
        let action = format!("{verb} {}", lowercase_first(&entry.action));
        let mut now = self.capture(repo, None)?;
        // The step refuses before it moves anything unless the files are as `from` has them.
        now.worktree.clone_from(&from.worktree);
        now.review.clone_from(&from.review);
        let copy = now.index.clone();
        let step = pending::PendingStep {
            target_id: entry.id,
            undo,
        };
        let entry_paths = self.paths_of(entry)?;
        self.begin_step(
            next_id(entries.iter()),
            action,
            &entry_paths,
            now,
            Some(step),
        )?;
        let stepped = self.step_entry(repo, git, entries, pos, undo);
        if entries[pos].undone == undo {
            self.save(entries)?;
        }
        self.finish();
        self.remove_unnamed(copy, entries.iter());
        stepped
    }

    fn step_entry(
        &self,
        repo: &Repo,
        git: &GitCli,
        entries: &mut [Entry],
        pos: usize,
        undo: bool,
    ) -> Result<String, Error> {
        let (verb, done) = if undo {
            ("undo", "undone")
        } else {
            ("redo", "redone")
        };
        let entry = &entries[pos];
        let (from, to) = if undo {
            (&entry.after, &entry.before)
        } else {
            (&entry.before, &entry.after)
        };
        let moved = branches_to_move(repo, entry)?;
        let stash_moved = stash_changed(entry);
        let all_paths = self.paths_of(entry)?;
        let lock = IndexLock::take(&self.git_dir)?;
        self.ensure_at(repo, git, entry, &all_paths, &moved, undo)?;
        let index = to
            .index
            .as_ref()
            .map(|name| self.files.read_index(name))
            .transpose()?;
        let files = match (&from.worktree, &to.worktree) {
            (Some(now), Some(target)) => {
                Some((now, target, changed(repo, &all_paths, now, target)?))
            }
            _ => None,
        };
        if let Some((.., paths)) = &files {
            repo.ensure_replaceable(paths, &format!("{verb} \"{}\"", entry.action))?;
        }
        let index_now = read_index_copy(&self.git_dir.join("index"), repo.gix().object_hash())?;
        let message = format!("gitgud: {verb} {}", entry.action);
        let roll_back = || {
            let refs = place_refs(repo, git, from, &moved, stash_moved, &message);
            let stash = if stash_moved {
                restore_stash_log(repo, from)
            } else {
                Ok(())
            };
            let config = branch_config::restore(repo, git, to, from, &moved);
            for failed in [refs, config, stash, self.restore_merge_files(from)] {
                if let Err(e) = failed {
                    eprintln!("gitgud: a failed {verb} wasn't put back whole: {e}");
                }
            }
        };
        move_refs(repo, git, from, to, &moved, stash_moved, &message)?;
        let restore_state = || -> Result<(), Error> {
            branch_config::restore(repo, git, from, to, &moved)?;
            if stash_moved {
                restore_stash_log(repo, to)?;
            }
            self.restore_merge_files(to)
        };
        restore_state()
            .and_then(|()| lock.commit(index.as_deref()))
            .inspect_err(|_| roll_back())?;

        let action = entry.action.clone();
        if let Some((now, target, paths)) = files
            && let Err(e) = restore_files(repo, git, target, &paths)
        {
            let back = put_back(repo, git, now, &paths)
                .and_then(|()| IndexLock::take(&self.git_dir)?.commit(index_now.as_deref()));
            if back.is_ok() {
                roll_back();
                return Err(Error::Refused(format!(
                    "can't {verb} \"{action}\": its files couldn't be put back: {e}"
                )));
            }
            entries[pos].undone = undo;
            return Err(Error::Refused(format!(
                "\"{action}\" was {done}, but its files couldn't be put back: {e}"
            )));
        }
        // Last, and only told: a proposal that can't be put back mustn't fail an undo already made.
        if let Some(review) = &to.review
            && let Err(e) = review.restore(repo, git)
        {
            eprintln!("gitgud: can't put back the review of a proposal: {e}");
        }
        let in_progress = !to.merge.is_empty();
        entries[pos].undone = undo;
        if in_progress {
            // git won't abort an operation while the index has other dates for its files.
            git.run_status(repo.root(), &["update-index", "-q", "--refresh"], None)?;
        }
        Ok(action)
    }

    /// Refuses when HEAD, the staged content, or (for destructive actions) the
    /// touched files differ from the side of `entry` the step starts from: something
    /// happened that the op log didn't see, and undoing over it would lose it.
    fn ensure_at(
        &self,
        repo: &Repo,
        git: &GitCli,
        entry: &Entry,
        paths: &[String],
        moved: &[String],
        undo: bool,
    ) -> Result<(), Error> {
        let step = Step::new(undo);
        let expected = if undo { &entry.after } else { &entry.before };
        if let Some(drift) = self.drift(repo, &self.here(repo)?, entry, expected, moved, step)? {
            return Err(step.refuse(&drift));
        }
        if let (Some(tree), false) = (&expected.worktree, paths.is_empty()) {
            let now = Snapshots::for_repo(repo).take_scoped(repo, git, paths)?;
            let changed = changed(repo, paths, &now, tree)?;
            if !changed.is_empty() {
                return Err(step.refuse(&edited(step, &entry.action, &changed)));
            }
        }
        Ok(())
    }

    /// Files the action wrote though its `paths` don't name them: a merge follows our
    /// renames. git only writes those it finds clean, so `before`'s tree has them as they were.
    fn unlisted_paths(
        &self,
        repo: &Repo,
        before: &State,
        paths: &[String],
    ) -> Result<Vec<String>, Error> {
        let Some(tree) = &before.worktree else {
            return Ok(Vec::new());
        };
        let then = match &before.index {
            Some(name) => self.files.read_index(name)?,
            None => Vec::new(),
        };
        let now = read_present(&self.git_dir.join("index"))?.unwrap_or_default();
        if then == now {
            return Ok(Vec::new());
        }
        let listed: HashSet<&str> = paths.iter().map(String::as_str).collect();
        let mut unlisted = Vec::new();
        for (path, staged) in index_changes(&then, &now, repo.gix().object_hash())? {
            if !listed.contains(path.as_str()) && blob_in(repo, tree, &path)? == staged {
                unlisted.push(path);
            }
        }
        Ok(unlisted)
    }

    /// The work-tree paths `entry` changed.
    fn paths_of(&self, entry: &Entry) -> Result<Vec<String>, Error> {
        if entry.before.worktree.is_some() && entry.is_packed() {
            self.files.read_paths(&paths_name(entry.id, entry.time))
        } else {
            Ok(entry.paths.clone())
        }
    }

    /// Moves a packed entry's paths, most of the log's size, to their own file.
    fn split_paths(&self, entry: &mut Entry) -> Result<(), Error> {
        if entry.before.worktree.is_some() && entry.is_packed() {
            let paths = std::mem::take(&mut entry.paths);
            self.files
                .write_paths(&paths_name(entry.id, entry.time), &paths)?;
        }
        Ok(())
    }

    /// As [`OpLog::load`], first packing the entries an older gitgud wrote.
    fn load_packed(&self) -> Result<Vec<Entry>, Error> {
        let mut entries = self.load()?;
        let raw: Vec<String> = entries
            .iter()
            .flat_map(|e| e.before.index.iter().chain(&e.after.index))
            .filter(|name| !is_packed(name) && self.files.path(name).exists())
            .cloned()
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        if raw.is_empty() {
            return Ok(entries);
        }
        let packed: HashMap<&str, String> = raw
            .par_iter()
            .map(|name| Ok((name.as_str(), self.files.pack_index(name)?)))
            .collect::<Result<_, Error>>()?;
        for entry in &mut entries {
            let names = [&mut entry.before.index, &mut entry.after.index];
            let mut renamed = false;
            for name in names.into_iter().flatten() {
                if let Some(new) = packed.get(name.as_str()) {
                    name.clone_from(new);
                    renamed = true;
                }
            }
            if renamed {
                self.split_paths(entry)?;
            }
        }
        self.save(&entries)?;
        self.remove_unnamed(raw, &entries);
        Ok(entries)
    }

    /// The undone entries and the others, packed.
    fn load_split(&self) -> Result<(Vec<Entry>, Vec<Entry>), Error> {
        Ok(self.load_packed()?.into_iter().partition(|e| e.undone))
    }

    fn load(&self) -> Result<Vec<Entry>, Error> {
        load_entries(&self.files.path("log.json"))
    }

    fn save(&self, entries: &[Entry]) -> Result<(), Error> {
        let log_path = self.files.path("log.json");
        let json = serde_json::to_vec(entries).map_err(read_err)?;
        crate::atomic_file::write_atomic(&log_path, &json, true).map_err(read_err)?;
        if let Ok(Some((log_len, log_mtime_ns))) = log_stamp(&log_path) {
            let (undo, redo) = labels_for(entries);
            let head = HeadSummary {
                log_len,
                log_mtime_ns,
                undo,
                redo,
            };
            if let Ok(head_json) = serde_json::to_vec(&head) {
                let _ = crate::atomic_file::write_atomic(
                    &self.files.path("head.json"),
                    &head_json,
                    false,
                );
            }
        }
        Ok(())
    }
}

/// An op-log label for an action on files: `Stage a.txt`, `Stage 3 files`.
pub fn label_paths(verb: &str, paths: &[String]) -> String {
    match paths {
        [one] => format!("{verb} {one}"),
        many => format!("{verb} {} files", many.len()),
    }
}

/// An op-log label for a commit: its subject, cut at 60 characters.
pub fn label_commit(message: &str) -> String {
    label_with_subject("Commit", message)
}

/// An op-log label for amending a commit: its subject, cut at 60 characters.
pub fn label_amend(message: &str) -> String {
    label_with_subject("Amend", message)
}

/// `verb` and the message's quoted subject, cut at 60 characters.
fn label_with_subject(verb: &str, message: &str) -> String {
    let subject = message.lines().next().unwrap_or("").trim();
    let short: String = subject.chars().take(60).collect();
    let cut = if short.len() < subject.len() {
        "…"
    } else {
        ""
    };
    format!("{verb} \"{short}{cut}\"")
}

fn load_entries(log_path: &Path) -> Result<Vec<Entry>, Error> {
    match read_present(log_path)? {
        Some(bytes) => serde_json::from_slice(&bytes).map_err(read_err),
        None => Ok(Vec::new()),
    }
}

fn next_id<'a>(entries: impl Iterator<Item = &'a Entry>) -> u64 {
    entries.map(|e| e.id).max().map_or(1, |n| n + 1)
}

fn labels_for(entries: &[Entry]) -> (Option<String>, Option<String>) {
    let done = entries.iter().rposition(|e| !e.undone);
    let undo = done.map(|i| entries[i].action.clone());
    let tail = done.map_or(entries, |i| &entries[i + 1..]);
    let redo = tail.iter().find(|e| e.undone).map(|e| e.action.clone());
    (undo, redo)
}

/// The size and time of a version of `log.json`.
type LogStamp = (u64, u128);

fn log_stamp(path: &Path) -> Result<Option<LogStamp>, Error> {
    match fs::metadata(path) {
        Ok(meta) => {
            let mtime = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_nanos());
            Ok(Some((meta.len(), mtime)))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(read_err(e)),
    }
}

fn prune_unchanged_branches(before: &mut Vec<(String, String)>, after: &mut Vec<(String, String)>) {
    let before_map: HashMap<&str, &str> = before
        .iter()
        .map(|(n, t)| (n.as_str(), t.as_str()))
        .collect();
    let after_map: HashMap<&str, &str> = after
        .iter()
        .map(|(n, t)| (n.as_str(), t.as_str()))
        .collect();
    let changed: HashSet<String> = before
        .iter()
        .chain(after.iter())
        .map(|(n, _)| n)
        .filter(|n| before_map.get(n.as_str()) != after_map.get(n.as_str()))
        .cloned()
        .collect();
    before.retain(|(n, _)| changed.contains(n));
    after.retain(|(n, _)| changed.contains(n));
}

/// `action` as the middle of a sentence.
fn lowercase_first(action: &str) -> String {
    let mut chars = action.chars();
    chars
        .next()
        .map(|c| c.to_lowercase().chain(chars).collect())
        .unwrap_or_default()
}

fn stash_changed(entry: &Entry) -> bool {
    entry.before.stash_ref != entry.after.stash_ref
        || entry.before.stash_log != entry.after.stash_log
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_entries_a_newer_gitgud_wrote_with_fields_it_does_not_know() {
        let json = r#"{"id":7,"time":1,"action":"Stage a.txt","undone":false,"tag":"new",
            "before":{"head":{"kind":"detached","id":"a","extra":1},"index":null,"later":[]},
            "after":{"head":{"kind":"branch","name":"refs/heads/main","tip":null},"index":"7-after.index"}}"#;
        let e: Entry = serde_json::from_str(json).unwrap();
        assert_eq!((e.id, e.action.as_str()), (7, "Stage a.txt"));
        assert!(e.paths.is_empty());
        assert_eq!(e.after.index.as_deref(), Some("7-after.index"));
    }

    #[test]
    fn labels_name_the_files_or_count_them() {
        assert_eq!(label_paths("Stage", &["a.txt".into()]), "Stage a.txt");
        assert_eq!(
            label_paths("Unstage", &["a".into(), "b".into()]),
            "Unstage 2 files"
        );
    }

    #[test]
    fn commit_labels_use_the_subject_cut_short() {
        assert_eq!(label_commit("Fix it\n\nbody"), "Commit \"Fix it\"");
        let long = "x".repeat(80);
        assert_eq!(
            label_commit(&long),
            format!("Commit \"{}…\"", "x".repeat(60))
        );
        assert_eq!(label_commit("ünïcødé"), "Commit \"ünïcødé\"");
    }

    #[test]
    fn caches_head_labels_prunes_unchanged_branches_and_batches_undo_to() {
        let repo = crate::testing::TestRepo::init();
        repo.write("a.txt", "1").commit_all("init");
        repo.git(&["branch", "other"]);
        let git = GitCli::new(&crate::git::locate().unwrap());
        let opened = crate::repo::open(repo.path()).unwrap();
        let log = OpLog::for_repo(&opened);

        repo.write("a.txt", "2");
        log.record(&opened, &git, "Stage a.txt", || {
            opened.stage(&git, &["a.txt".into()])
        })
        .unwrap();
        repo.write("b.txt", "1");
        log.record(&opened, &git, "Stage b.txt", || {
            opened.stage(&git, &["b.txt".into()])
        })
        .unwrap();

        let entries = log.entries().unwrap();
        assert_eq!(entries.len(), 2);
        assert!(
            entries[0].before.branches.is_empty() && entries[0].after.branches.is_empty(),
            "unchanged branches omitted"
        );
        assert!(opened.git_dir().join("gitgud/oplog/head.json").is_file());
        assert_eq!(
            log.undo_redo_labels().unwrap(),
            (Some("Stage b.txt".into()), None)
        );

        let first_id = entries[0].id;
        let label = log.undo_to(&opened, &git, first_id).unwrap();
        assert_eq!(label, "Stage a.txt");
        assert_eq!(
            log.undo_redo_labels().unwrap(),
            (None, Some("Stage a.txt".into()))
        );
    }

    #[test]
    fn keeps_the_stash_only_in_entries_that_moved_it() {
        let repo = crate::testing::TestRepo::init();
        repo.write("a.txt", "1").commit_all("init");
        repo.write("a.txt", "2");
        repo.git(&["stash"]);
        let git = GitCli::new(&crate::git::locate().unwrap());
        let opened = crate::repo::open(repo.path()).unwrap();
        let log = OpLog::for_repo(&opened);

        repo.write("b.txt", "1");
        log.record(&opened, &git, "Stage b.txt", || {
            opened.stage(&git, &["b.txt".into()])
        })
        .unwrap();
        log.record(&opened, &git, "Drop stash", || {
            git.run(opened.root(), &["stash", "drop"], None).map(|_| ())
        })
        .unwrap();

        let entries = log.entries().unwrap();
        let stash = |s: &State| (s.stash_ref.is_some(), s.stash_log.is_some());
        assert_eq!(stash(&entries[0].before), (false, false), "unmoved");
        assert_eq!(stash(&entries[0].after), (false, false));
        assert_eq!(stash(&entries[1].before), (true, true), "dropped");
        assert_eq!(stash(&entries[1].after), (false, false));

        log.undo(&opened, &git).unwrap();
        assert_eq!(repo.git(&["stash", "list"]).lines().count(), 1);
    }
}
