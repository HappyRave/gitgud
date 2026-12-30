use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::half_done::patiently;
use super::restore::IndexLock;
use super::state::State;
use super::{Entry, OpLog};
use crate::cli::GitCli;
use crate::clock::now_secs;
use crate::file_lock::FileLock;
use crate::paths::read_present;
use crate::repo::{Error, Repo, read_err};

/// The action under way, in the op-log folder. It is still there when gitgud died in it.
pub(super) const PENDING: &str = "pending.json";

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub(super) struct PendingStep {
    pub(super) target_id: u64,
    pub(super) undo: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct PendingFile {
    #[serde(flatten)]
    pub(super) entry: Entry,
    #[serde(default)]
    pub(super) step: Option<PendingStep>,
}

impl OpLog {
    /// Keeps every other gitgud out of this log until dropped.
    pub(super) fn lock(&self) -> Result<FileLock, Error> {
        FileLock::acquire(
            &self.lock_path(),
            "another gitgud is working in this repository; try again once it's done",
        )
    }

    fn lock_path(&self) -> PathBuf {
        self.git_dir.join("gitgud").join("oplog.lock")
    }

    /// Writes down that `action` starts, with the repo at `before`.
    pub(super) fn begin(
        &self,
        id: u64,
        action: String,
        paths: &[String],
        before: State,
    ) -> Result<(), Error> {
        self.begin_step(id, action, paths, before, None)
    }

    /// As [`OpLog::begin`], recording the target entry when `action` is an undo or redo.
    pub(super) fn begin_step(
        &self,
        id: u64,
        action: String,
        paths: &[String],
        before: State,
        step: Option<PendingStep>,
    ) -> Result<(), Error> {
        let destructive = before.worktree.is_some();
        let entry = Entry {
            id,
            time: now_secs(),
            action,
            undone: false,
            paths: paths.to_vec(),
            after: before.clone(),
            before,
        };
        let pending = PendingFile { entry, step };
        let json = serde_json::to_vec(&pending).map_err(read_err)?;
        crate::atomic_file::write_atomic(&self.files.path(PENDING), &json, destructive)
            .map_err(read_err)
    }

    /// The action [`OpLog::begin`] wrote down is over, and in the log if it belongs there.
    pub(super) fn finish(&self) {
        if let Err(e) = fs::remove_file(self.files.path(PENDING))
            && e.kind() != std::io::ErrorKind::NotFound
        {
            eprintln!("gitgud: can't forget the action that just ended: {e}");
        }
    }

    /// Whether an action is under way, or gitgud died in one: [`OpLog::recover`] tells.
    pub fn is_pending(&self) -> bool {
        self.files.path(PENDING).exists()
    }

    /// Records the action another gitgud died in, so it can be undone. Does nothing while
    /// that gitgud still runs.
    ///
    /// # Errors
    /// [`Error::Refused`] while a git it left behind still works on the index, or an error
    /// reading or writing the log.
    pub fn recover(&self, repo: &Repo, git: &GitCli) -> Result<(), Error> {
        match FileLock::try_acquire(&self.lock_path())? {
            Some(_lock) => self.recover_locked(repo, git),
            None => Ok(()),
        }
    }

    /// As [`OpLog::recover`], for a caller that holds [`OpLog::lock`].
    pub(super) fn recover_locked(&self, repo: &Repo, git: &GitCli) -> Result<(), Error> {
        let Some(pending) = load_pending(&self.files.path(PENDING))? else {
            return Ok(());
        };
        let PendingFile { mut entry, step } = pending;
        if let Some(PendingStep { target_id, undo }) = step {
            let mut all = self.load_packed()?;
            if let Some(idx) = all.iter().position(|e| e.id == target_id) {
                if all[idx].undone == undo {
                    self.remove_unnamed(entry.files(), all.iter());
                    self.finish();
                    return Ok(());
                }
                drop(IndexLock::take(&self.git_dir)?);
                let destructive = entry.before.worktree.is_some().then_some(&*entry.paths);
                let looked =
                    patiently(|| self.look_after(repo, git, &entry.before, destructive, false));
                let hash_kind = repo.gix().object_hash();
                if let Ok((paths, _, after)) = looked {
                    if self
                        .same_state(&after, &entry.before, hash_kind)
                        .unwrap_or(false)
                    {
                        self.remove_unnamed(entry.files(), all.iter());
                        self.finish();
                        return Ok(());
                    }
                    (entry.paths, entry.after) = (paths, after);
                }
                entry.action.push_str(" (interrupted)");
                entry.keep_what_moved();
                let mut copied: Vec<String> = entry.files().collect();
                if self.split_paths(&mut entry).is_ok() {
                    copied = entry.files().collect();
                }
                let insert_at = all
                    .iter()
                    .rposition(|e| !e.undone)
                    .map_or(0, |last| last + 1);
                all.insert(insert_at, entry);
                let pruned = self.prune_collect(&mut all);
                self.save(&all)?;
                self.remove_unnamed(
                    pruned.iter().flat_map(Entry::files).chain(copied),
                    all.iter(),
                );
                self.finish();
                return Ok(());
            }
        }
        let (undone, entries) = self.load_split()?;
        let recorded = entries.iter().chain(&undone).any(|e| e.id >= entry.id);
        if !recorded {
            drop(IndexLock::take(&self.git_dir)?);
            let destructive = entry.before.worktree.is_some().then_some(&*entry.paths);
            let looked =
                patiently(|| self.look_after(repo, git, &entry.before, destructive, false));
            let moved = looked.and_then(|(paths, _, after)| {
                (entry.paths, entry.after) = (paths, after);
                let same =
                    self.same_state(&entry.before, &entry.after, repo.gix().object_hash())?;
                Ok(!same)
            });
            // Recorded even so: "Restore these files" only needs what was there before.
            let moved = moved.unwrap_or_else(|e| {
                eprintln!("gitgud: can't tell what \"{}\" left: {e}", entry.action);
                true
            });
            if moved {
                entry.action.push_str(" (interrupted)");
                entry.keep_what_moved();
                self.append(repo, git, entry, entries, undone)?;
            } else {
                self.remove_unnamed(entry.files(), entries.iter().chain(&undone));
            }
        }
        self.finish();
        Ok(())
    }
}

/// The action the log at `path` was in the middle of, `None` when there is none.
pub(super) fn load_pending(path: &Path) -> Result<Option<PendingFile>, Error> {
    let Some(bytes) = read_present(path)? else {
        return Ok(None);
    };
    match serde_json::from_slice(&bytes) {
        Ok(pending) => Ok(Some(pending)),
        // Cut short with the power, before the action began to matter.
        Err(e) => {
            eprintln!("gitgud: {} can't be read: {e}", path.display());
            Ok(None)
        }
    }
}
