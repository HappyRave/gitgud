use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::branches::reject_option_like;
use crate::cli::GitCli;
use crate::library::{AddRepoEntry, LibraryStore, display_path};
use crate::partial_lfs::{self, PartialState};
use crate::progress::{Cancel, Progress};
use crate::repo::Error;
use crate::task::run_progress;

/// What to clone, and where to.
#[derive(Debug, Clone, Copy)]
pub struct CloneSpec<'a> {
    pub url: &'a str,
    pub dest: &'a Path,
    /// Turns `core.longpaths` on in the clone.
    pub long_paths: bool,
    /// Leaves the LFS files as pointers.
    pub skip_lfs: bool,
}

/// Clones as `spec` says and adds the clone to `library`, in the folder `folder_path`. With
/// `spec.skip_lfs`, partial LFS is then turned on and what the build's scenes use downloaded.
///
/// # Errors
/// [`Error::Refused`] on invalid input, library registration failure, or partial-LFS download failure;
/// [`Error::Cancelled`] on cancel; [`Error::Command`] when git or git-lfs fails.
pub fn clone_into_library(
    git: &GitCli,
    library: &LibraryStore,
    spec: CloneSpec<'_>,
    folder_path: Option<String>,
    cancel: &Cancel,
    on_progress: &mut dyn FnMut(Progress),
) -> Result<String, Error> {
    let cloned = clone_repo(git, spec, cancel, on_progress)?;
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
    if spec.skip_lfs {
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
        .map_err(|e| match e {
            Error::Cancelled => e,
            e => Error::Refused(format!(
                "Cloned with every LFS file as a pointer, but downloading what the build uses failed: {e}"
            )),
        })?;
    }
    library.refresh_summaries(std::slice::from_ref(&path_str))?;
    Ok(path_str)
}

/// Clones as `spec` says, with progress and process-tree cancellation. LFS files are left
/// as pointers by the checkout, then (unless `skip_lfs`) downloaded together with one meter
/// (files, bytes, speed) and written into the work tree, as a pull does. When cancelled or
/// failed, leaves `dest` as it was: missing or empty.
///
/// # Errors
/// [`Error::Refused`] for invalid arguments or non-empty `dest`, [`Error::Cancelled`] on cancel,
/// [`Error::Command`] when git or git-lfs fails.
pub fn clone_repo(
    git: &GitCli,
    spec: CloneSpec<'_>,
    cancel: &Cancel,
    on_progress: &mut dyn FnMut(Progress),
) -> Result<PathBuf, Error> {
    let dest = spec.dest;
    let spec = CloneSpec {
        url: reject_option_like(spec.url, "repository URL")?,
        ..spec
    };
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

    let result = clone_into(git, spec, parent, cancel, on_progress);
    if result.is_err()
        && dest.exists()
        && let Err(e) = clear(dest, existed)
    {
        eprintln!("gitgud: cannot clear {}: {e}", dest.display());
    }
    result.map(|()| dest.to_path_buf())
}

/// Deletes what a clone left in `dest`, and `dest` too unless it `existed` before. Tries for
/// about a second: a git that was killed holds its files a moment longer.
fn clear(dest: &Path, existed: bool) -> std::io::Result<()> {
    let delete = || {
        if existed {
            empty_folder(dest)
        } else {
            std::fs::remove_dir_all(dest)
        }
    };
    for delay in [20, 40, 80, 160, 320, 640] {
        if delete().is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(delay));
    }
    delete()
}

fn empty_folder(dir: &Path) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            std::fs::remove_dir_all(entry.path())?;
        } else {
            std::fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

fn clone_into(
    git: &GitCli,
    spec: CloneSpec<'_>,
    parent: &Path,
    cancel: &Cancel,
    on_progress: &mut dyn FnMut(Progress),
) -> Result<(), Error> {
    let CloneSpec {
        url,
        dest,
        long_paths,
        skip_lfs,
    } = spec;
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

#[cfg(all(test, windows))]
mod tests {
    use std::os::windows::fs::OpenOptionsExt;

    use super::*;

    #[test]
    fn a_clone_s_leftovers_go_once_the_git_that_was_killed_lets_go_of_them() {
        for existed in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let dest = root.path().join("clone");
            std::fs::create_dir_all(dest.join(".git")).unwrap();
            let file = dest.join(".git/config");
            std::fs::write(&file, "x").unwrap();
            let held = std::fs::OpenOptions::new()
                .read(true)
                .share_mode(0)
                .open(&file)
                .unwrap();
            let git = std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(200));
                drop(held);
            });
            clear(&dest, existed).unwrap();
            git.join().unwrap();
            assert_eq!(dest.exists(), existed);
            assert!(!dest.join(".git").exists());
        }
    }
}
