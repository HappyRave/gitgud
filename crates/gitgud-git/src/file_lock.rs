use std::fs::{self, File, TryLockError};
use std::path::Path;
use std::time::{Duration, Instant};

use crate::repo::{Error, read_err};

const WAIT: Duration = Duration::from_secs(5);

/// A lock between processes, held by the open file, so a crash gives it back. The file itself
/// stays: deleting it would let one process lock the deleted file and another a new one.
pub struct FileLock(File);

impl FileLock {
    /// Locks the file at `path`, created when missing. Waits five seconds for another holder.
    ///
    /// # Errors
    /// [`Error::Refused`] with `busy` when it is still held, [`Error::Read`] when the file can't
    /// be opened.
    pub fn acquire(path: &Path, busy: &str) -> Result<Self, Error> {
        let start = Instant::now();
        loop {
            if let Some(lock) = Self::try_acquire(path)? {
                return Ok(lock);
            }
            if start.elapsed() >= WAIT {
                return Err(Error::Refused(busy.to_owned()));
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// As [`FileLock::acquire`], but `None` at once when it is held.
    ///
    /// # Errors
    /// [`Error::Read`] when the file can't be opened.
    pub fn try_acquire(path: &Path) -> Result<Option<Self>, Error> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(read_err)?;
        }
        let file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)
            .map_err(read_err)?;
        match file.try_lock() {
            Ok(()) => Ok(Some(Self(file))),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(e)) => Err(read_err(e)),
        }
    }
}

impl Drop for FileLock {
    fn drop(&mut self) {
        // Windows frees the lock of a file that is only closed some time later.
        let _ = self.0.unlock();
    }
}
