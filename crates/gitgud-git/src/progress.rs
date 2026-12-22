use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};
use tempfile::{Builder, TempPath};

use crate::repo::{Error, read_err};

/// Shared flag that stops a running task; cheap to clone.
#[derive(Debug, Clone, Default)]
pub struct Cancel {
    flag: Arc<AtomicBool>,
    parent: Option<Arc<Cancel>>,
}

impl Cancel {
    pub fn cancel(&self) {
        self.flag.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.flag.load(Ordering::SeqCst) || self.parent.as_ref().is_some_and(|p| p.is_cancelled())
    }

    /// Creates a child cancel token that also triggers when `self` is cancelled,
    /// while cancelling the child does not cancel `self`.
    #[must_use]
    pub fn child(&self) -> Self {
        Self {
            flag: Arc::default(),
            parent: Some(Arc::new(self.clone())),
        }
    }

    /// Whether `other` is a clone of this token.
    pub fn same(&self, other: &Cancel) -> bool {
        Arc::ptr_eq(&self.flag, &other.flag)
    }
}

/// One progress line from git, e.g. `Receiving objects:  45% (450/1000)`, or a
/// step with nothing to count yet (`total` 0).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
pub struct Progress {
    pub phase: String,
    pub percent: u8,
    pub done: u64,
    pub total: u64,
    /// Bytes moved so far, for downloads that know them.
    pub bytes: Option<ByteProgress>,
    pub cancellable: bool,
}

impl Progress {
    /// A step that has started but has nothing to count.
    pub fn step(phase: &str) -> Self {
        Self {
            phase: phase.to_owned(),
            percent: 0,
            done: 0,
            total: 0,
            bytes: None,
            cancellable: true,
        }
    }

    /// An integration step where cancelling is disabled in the UI.
    pub fn uncancellable_step(phase: &str) -> Self {
        Self {
            cancellable: false,
            ..Self::step(phase)
        }
    }
}

/// Bytes downloaded out of `total` (0 when unknown), with the recent speed and
/// the time left at that speed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ByteProgress {
    pub done: u64,
    pub total: u64,
    pub per_sec: u64,
    pub eta_secs: Option<u64>,
}

/// Progress parsed from `GIT_LFS_PROGRESS` (`<dir> <files_done>/<files_total> <bytes_done>/<bytes_total> <file>`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LfsProgress {
    pub state: String,
    pub files_done: u64,
    pub files_total: u64,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub current_file: String,
}

/// Parses one line written by git-lfs to `GIT_LFS_PROGRESS`.
#[must_use]
pub fn parse_lfs_progress_line(line: &str) -> Option<LfsProgress> {
    let mut parts = line.trim().splitn(4, char::is_whitespace);
    let state = parts.next()?.trim();
    let files = parts.next()?.trim();
    let bytes = parts.next()?.trim();
    let current_file = parts.next().unwrap_or("").trim().to_owned();
    let (fd, ft) = files.split_once('/')?;
    let (bd, bt) = bytes.split_once('/')?;
    Some(LfsProgress {
        state: state.to_owned(),
        files_done: fd.parse().ok()?,
        files_total: ft.parse().ok()?,
        bytes_done: bd.parse().ok()?,
        bytes_total: bt.parse().ok()?,
        current_file,
    })
}

pub(crate) struct TempProgressFile {
    _guard: TempPath,
    pub(crate) path: PathBuf,
}

impl TempProgressFile {
    pub(crate) fn create() -> Result<Self, Error> {
        let named = Builder::new()
            .prefix("gitgud-lfs-progress-")
            .suffix(".log")
            .tempfile()
            .map_err(read_err)?;
        let temp_path = named.into_temp_path();
        let path = temp_path.to_path_buf();
        Ok(Self {
            _guard: temp_path,
            path,
        })
    }
}

pub(crate) struct LfsTail {
    reader: Option<BufReader<File>>,
    partial: String,
}

impl LfsTail {
    pub(crate) fn open(path: &Path) -> Self {
        Self {
            reader: File::open(path).ok().map(BufReader::new),
            partial: String::new(),
        }
    }

    /// Every line git-lfs added since the last poll, buffering incomplete trailing lines.
    pub(crate) fn poll_all(&mut self) -> Vec<LfsProgress> {
        let mut lines = Vec::new();
        let Some(r) = self.reader.as_mut() else {
            return lines;
        };
        loop {
            let before = self.partial.len();
            match r.read_line(&mut self.partial) {
                Ok(0) | Err(_) => break,
                Ok(_) if self.partial.ends_with('\n') => {
                    let full = std::mem::take(&mut self.partial);
                    lines.extend(parse_lfs_progress_line(&full));
                }
                Ok(_) if self.partial.len() == before => break,
                Ok(_) => {}
            }
        }
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_child_propagates_parent_without_reversing() {
        let parent = Cancel::default();
        let child = parent.child();
        assert!(!parent.is_cancelled());
        assert!(!child.is_cancelled());
        child.cancel();
        assert!(child.is_cancelled());
        assert!(!parent.is_cancelled());

        let child2 = parent.child();
        parent.cancel();
        assert!(child2.is_cancelled());

        let step = Progress::uncancellable_step("Saving undo snapshot");
        assert!(!step.cancellable);
        assert!(Progress::step("Fetching").cancellable);
    }

    #[test]
    fn parses_git_lfs_progress_line() {
        let parsed =
            parse_lfs_progress_line("download 2/5 1048576/5242880 Assets/Textures/skybox.tga")
                .expect("valid lfs line");
        assert_eq!(parsed.state, "download");
        assert_eq!(parsed.files_done, 2);
        assert_eq!(parsed.files_total, 5);
        assert_eq!(parsed.bytes_done, 1_048_576);
        assert_eq!(parsed.bytes_total, 5_242_880);
        assert_eq!(parsed.current_file, "Assets/Textures/skybox.tga");
    }

    #[test]
    fn ignores_malformed_lfs_progress_line() {
        assert!(parse_lfs_progress_line("something else").is_none());
        assert!(parse_lfs_progress_line("download bad 1/2 a").is_none());
    }

    #[test]
    fn lfs_tail_buffers_partial_lines_until_newline() {
        use std::io::Write;
        let tmp = TempProgressFile::create().unwrap();
        let mut writer = std::fs::OpenOptions::new()
            .append(true)
            .open(&tmp.path)
            .unwrap();
        let mut tail = LfsTail::open(&tmp.path);

        writer.write_all(b"download 1/2 100/200").unwrap();
        writer.flush().unwrap();
        assert!(tail.poll_all().is_empty());

        writer.write_all(b" Assets/a.png\n").unwrap();
        writer.flush().unwrap();
        let got = tail.poll_all();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].current_file, "Assets/a.png");
    }
}
