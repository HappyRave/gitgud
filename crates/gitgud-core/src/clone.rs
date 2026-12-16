use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tempfile::{Builder, TempPath};

use crate::branches::reject_option_like;
use crate::cli::GitCli;
use crate::library::{AddRepoEntry, LibraryStore, display_path};
use crate::partial_lfs::{self, PartialState};
use crate::repo::{Error, read_err};
use crate::task::{Cancel, Progress, run_progress};

/// Clones `url` into `dest`, adds it to `library`, optionally downloads partial-LFS build scenes,
/// and refreshes its summary.
///
/// # Errors
/// [`Error::Refused`] on invalid input, library registration failure, or partial-LFS download failure;
/// [`Error::Cancelled`] on cancel; [`Error::Command`] when git or git-lfs fails.
#[allow(clippy::too_many_arguments)]
pub fn clone_into_library(
    git: &GitCli,
    library: &LibraryStore,
    url: &str,
    dest: &Path,
    folder_path: Option<String>,
    long_paths: bool,
    lfs_partial: bool,
    cancel: &Cancel,
    on_progress: &mut dyn FnMut(Progress),
) -> Result<String, Error> {
    let cloned = clone_repo(git, url, dest, long_paths, lfs_partial, cancel, on_progress)?;
    let path_str = display_path(&cloned);
    library
        .add_repos(&[AddRepoEntry {
            path: path_str.clone(),
            folder_path,
            name: None,
        }])
        .map_err(|e| {
            Error::Refused(format!(
                "Cloned to {path_str}, but adding it to the Library failed: {e}"
            ))
        })?;
    if lfs_partial {
        // Pointers came down; now what the build's scenes use (R10-B).
        let repo = crate::repo::open(&cloned)?;
        partial_lfs::apply(
            git,
            &repo,
            Some(&PartialState::build()),
            &|step| step(),
            &mut |p: Progress| {
                on_progress(Progress {
                    phase: format!("LFS: {}", p.phase),
                    ..p
                });
            },
            cancel,
        )
        .map_err(|e| {
            Error::Refused(format!(
                "Cloned with every LFS file as a pointer, but downloading what the build uses failed: {e}"
            ))
        })?;
    }
    library.refresh_summaries(std::slice::from_ref(&path_str))?;
    Ok(path_str)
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

/// Clones `url` into `dest` with progress and process-tree cancellation. LFS files are left
/// as pointers by the checkout, then (unless `skip_lfs`) downloaded together with one meter
/// (files, bytes, speed) and written into the work tree, as a pull does. Removes `dest` if
/// this clone created it and was cancelled or failed.
///
/// # Errors
/// [`Error::Refused`] for invalid arguments or non-empty `dest`, [`Error::Cancelled`] on cancel,
/// [`Error::Command`] when git or git-lfs fails.
pub fn clone_repo(
    git: &GitCli,
    url: &str,
    dest: &Path,
    long_paths: bool,
    skip_lfs: bool,
    cancel: &Cancel,
    on_progress: &mut dyn FnMut(Progress),
) -> Result<PathBuf, Error> {
    let url = reject_option_like(url, "repository URL")?;
    if dest.as_os_str().is_empty() {
        return Err(Error::Refused("destination folder can't be empty".into()));
    }
    let existed = dest.exists();
    if existed {
        let non_empty = std::fs::read_dir(dest)
            .map(|mut d| d.next().is_some())
            .unwrap_or(true);
        if non_empty {
            return Err(Error::Refused(format!(
                "destination folder already exists and is not empty: {}",
                dest.display()
            )));
        }
    }
    let parent = dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent)
        .map_err(|e| Error::Read(format!("cannot create {}: {e}", parent.display())))?;

    let result = clone_into(
        git,
        url,
        dest,
        parent,
        long_paths,
        skip_lfs,
        cancel,
        on_progress,
    );
    if result.is_err() && !existed {
        let _ = std::fs::remove_dir_all(dest);
    }
    result.map(|()| dest.to_path_buf())
}

#[allow(clippy::too_many_arguments)]
fn clone_into(
    git: &GitCli,
    url: &str,
    dest: &Path,
    parent: &Path,
    long_paths: bool,
    skip_lfs: bool,
    cancel: &Cancel,
    on_progress: &mut dyn FnMut(Progress),
) -> Result<(), Error> {
    let dest_str = dest.to_string_lossy().into_owned();
    let mut args = vec!["clone", "--progress"];
    if long_paths {
        args.extend(["--config", "core.longpaths=true"]);
    }
    args.extend(["--", url, &dest_str]);
    let mut cmd = git.command(parent, &args);
    // The smudge filter would fetch each LFS file in turn, unmetered.
    cmd.env("GIT_LFS_SKIP_SMUDGE", "1");
    run_progress(cmd, &args, on_progress, cancel)?;
    if skip_lfs {
        return Ok(());
    }

    let repo = crate::repo::open(dest)?;
    if repo.gix().head_id().is_err() || !repo.uses_lfs_at("HEAD")? {
        return Ok(());
    }
    let remotes = git.run(dest, &["remote"], None)?;
    let Some(remote) = remotes.lines().next() else {
        return Err(Error::Read(format!(
            "{} has no remote after cloning",
            dest.display()
        )));
    };
    repo.fetch_lfs(git, remote, "HEAD", false, on_progress, cancel)?;
    on_progress(Progress::step("Updating files"));
    git.run_with_progress(dest, &["lfs", "checkout"], on_progress, cancel)?;
    Ok(())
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
