use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

use super::LibraryState;
use crate::atomic_file::write_atomic;
use crate::file_lock::FileLock;
use crate::repo::{Error, read_err};
use crate::sync::lock;

/// The JSON file the Library is kept in, with the backup beside it.
pub(super) struct LibraryFile {
    path: PathBuf,
    backed_up: AtomicBool,
    /// Length and date of the file as this gitgud last read or wrote it.
    seen: Mutex<Option<(u64, SystemTime)>>,
}

impl LibraryFile {
    pub(super) fn new(path: PathBuf) -> Self {
        Self {
            path,
            backed_up: AtomicBool::new(false),
            seen: Mutex::new(None),
        }
    }

    /// Keeps every other gitgud from saving the Library until dropped.
    pub(super) fn lock(&self) -> Result<FileLock, Error> {
        FileLock::acquire(
            &self.path.with_extension("lock"),
            "another gitgud is saving the Library; try again",
        )
    }

    /// The Library another gitgud saved since this one last read or wrote the file.
    pub(super) fn load_changed(&self) -> Result<Option<LibraryState>, Error> {
        let now = self.stamp();
        if now.is_none() || now == *lock(&self.seen) {
            return Ok(None);
        }
        self.load().map(Some)
    }

    fn stamp(&self) -> Option<(u64, SystemTime)> {
        let meta = std::fs::metadata(&self.path).ok()?;
        Some((meta.len(), meta.modified().ok()?))
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    /// An earlier good library file, kept so a crash mid-save can't lose the Library.
    fn backup(&self) -> PathBuf {
        self.path.with_extension("json.bak")
    }

    /// The Library in the file, or in its backup when the file was left broken (a crash
    /// mid-save) or is gone. A broken file is kept beside it as `.corrupt`.
    pub(super) fn load(&self) -> Result<LibraryState, Error> {
        let file = &self.path;
        let parse = |path: &Path| -> Result<LibraryState, String> {
            let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
            serde_json::from_str(&text).map_err(|e| e.to_string())
        };
        let gone = !file.try_exists().map_err(read_err)?;
        if gone && !self.backup().exists() {
            return Ok(LibraryState::default());
        }
        let stamp = self.stamp();
        let broken = match parse(file) {
            Ok(state) if state.version > LibraryState::default().version => {
                return Err(Error::Read(format!(
                    "{} was saved by a newer gitgud (format {}); update gitgud to open it",
                    file.display(),
                    state.version
                )));
            }
            Ok(state) => {
                *lock(&self.seen) = stamp;
                return Ok(state);
            }
            Err(e) => e,
        };
        let backup = self.backup();
        match std::fs::read(&backup).and_then(|bytes| {
            let state: LibraryState = serde_json::from_slice(&bytes)
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
            Ok((bytes, state))
        }) {
            Ok((_, state)) if state.version > LibraryState::default().version => {
                Err(Error::Read(format!(
                    "{} was saved by a newer gitgud (format {}); update gitgud to open it",
                    backup.display(),
                    state.version
                )))
            }
            // The next save writes the file.
            Ok((_, state)) if gone => {
                eprintln!(
                    "gitgud: {} is gone; opened its backup {}",
                    file.display(),
                    backup.display()
                );
                Ok(state)
            }
            Ok((backup_bytes, state)) => {
                // Copied, not moved: a crash here must not leave no file at all.
                let aside = file.with_extension("json.corrupt");
                std::fs::copy(file, &aside).map_err(read_err)?;
                write_atomic(file, &backup_bytes, true).map_err(read_err)?;
                *lock(&self.seen) = self.stamp();
                self.backed_up.store(true, Ordering::Relaxed);
                eprintln!(
                    "gitgud: {} was broken ({broken}); restored its backup, kept it as {}",
                    file.display(),
                    aside.display()
                );
                Ok(state)
            }
            Err(_) if gone => Ok(LibraryState::default()),
            Err(_) => Err(Error::Read(format!(
                "corrupt library file {}: {broken}",
                file.display()
            ))),
        }
    }

    /// Writes `state`. The first save over an existing file copies it to its backup before.
    pub(super) fn save(&self, state: &LibraryState) -> Result<(), Error> {
        let data = serde_json::to_vec_pretty(state)
            .map_err(|e| Error::Read(format!("serialize library: {e}")))?;
        if !self.backed_up.load(Ordering::Relaxed) {
            match std::fs::read(&self.path) {
                Ok(existing) => {
                    write_atomic(&self.backup(), &existing, true).map_err(read_err)?;
                    self.backed_up.store(true, Ordering::Relaxed);
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(read_err(e)),
            }
        }
        write_atomic(&self.path, &data, true).map_err(read_err)?;
        *lock(&self.seen) = self.stamp();
        Ok(())
    }
}
