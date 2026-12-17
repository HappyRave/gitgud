use std::path::{Path, PathBuf};

use crate::branches::reject_option_like;
use crate::cli::GitCli;
use crate::library::{AddRepoEntry, LibraryStore, display_path};
use crate::partial_lfs::{self, PartialState};
use crate::progress::{Cancel, Progress};
pub use crate::progress::{LfsProgress, parse_lfs_progress_line};
use crate::repo::Error;
use crate::task::run_progress;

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
