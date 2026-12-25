use std::fs;
use std::path::{Path, PathBuf};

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
        let json = serde_json::to_vec(&entry).map_err(read_err)?;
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
        let Some(mut entry) = load_pending(&self.files.path(PENDING))? else {
            return Ok(());
        };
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
pub(super) fn load_pending(path: &Path) -> Result<Option<Entry>, Error> {
    let Some(bytes) = read_present(path)? else {
        return Ok(None);
    };
    match serde_json::from_slice(&bytes) {
        Ok(entry) => Ok(Some(entry)),
        // Cut short with the power, before the action began to matter.
        Err(e) => {
            eprintln!("gitgud: {} can't be read: {e}", path.display());
            Ok(None)
        }
    }
}
