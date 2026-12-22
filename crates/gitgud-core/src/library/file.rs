use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use super::LibraryState;
use crate::atomic_file::write_atomic;
use crate::repo::{Error, read_err};

/// The JSON file the Library is kept in, with the backup beside it.
pub(super) struct LibraryFile {
    path: PathBuf,
    backed_up: AtomicBool,
}

impl LibraryFile {
    pub(super) fn new(path: PathBuf) -> Self {
        Self {
            path,
            backed_up: AtomicBool::new(false),
        }
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    /// An earlier good library file, kept so a crash mid-save can't lose the Library.
    fn backup(&self) -> PathBuf {
        self.path.with_extension("json.bak")
    }

    /// The Library in the file, or in its backup when the file was left broken (a crash
    /// mid-save). The broken file is kept beside it as `.corrupt`.
    pub(super) fn load(&self) -> Result<LibraryState, Error> {
        let file = &self.path;
        let parse = |path: &Path| -> Result<LibraryState, String> {
            let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
            serde_json::from_str(&text).map_err(|e| e.to_string())
        };
        if !file.exists() {
            return Ok(LibraryState::default());
        }
        let broken = match parse(file) {
            Ok(state) if state.version > LibraryState::default().version => {
                return Err(Error::Read(format!(
                    "{} was saved by a newer gitgud (format {}); update gitgud to open it",
                    file.display(),
                    state.version
                )));
            }
            Ok(state) => return Ok(state),
            Err(e) => e,
        };
        match parse(&self.backup()) {
            Ok(state) => {
                let aside = file.with_extension("json.corrupt");
                std::fs::rename(file, &aside).map_err(read_err)?;
                eprintln!(
                    "gitgud: {} was broken ({broken}); loaded its backup, kept it as {}",
                    file.display(),
                    aside.display()
                );
                Ok(state)
            }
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
        write_atomic(&self.path, &data, true).map_err(read_err)
    }
}
