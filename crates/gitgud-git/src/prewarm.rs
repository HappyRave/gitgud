use std::io::{BufWriter, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;

use crate::cli::GitCli;
use crate::repo::{Error, Repo, read_err};

/// Staging at least this many paths writes their blobs ahead, in one pack. Below it `git add`'s
/// own loose objects are quick enough, and `fast-import` would explode a small pack into loose
/// objects anyway (`fastimport.unpackLimit`, 100).
pub(crate) const PREWARM_MIN: usize = 100;
/// Larger files are left to `git add`: up to 40 are held in memory here at once, and a loose
/// object costs them nothing next to reading them.
const PREWARM_MAX_FILE: u64 = 4 << 20;

/// [`prewarm_blobs`] for a git command about to hash `paths` itself, which writes whatever is
/// missing: few paths need no head start, and a failed one only makes git slower.
pub(crate) fn head_start(git: &GitCli, repo: &Repo, paths: &[String]) {
    if paths.len() >= PREWARM_MIN
        && let Err(e) = prewarm_blobs(git, repo, paths)
    {
        eprintln!("gitgud: writing blobs ahead of git failed, going the slow way: {e}");
    }
}

/// Writes the blobs `git add` is about to write for `paths` into one pack with
/// `git fast-import`, so `git add` finds them present instead of creating one loose object
/// file each (3+ ms apiece on Windows: 15 s for 4,500 new files). The contents go through
/// git's to-git conversion (gix's filter pipeline), and `git add` still hashes every file
/// itself: a blob that came out differently is written by `git add` as usual. LFS files are
/// left out (their clean filter would run twice). Returns how many blobs were written.
///
/// # Errors
/// Git's error from `fast-import`, or a read failure.
pub(crate) fn prewarm_blobs(git: &GitCli, repo: &Repo, paths: &[String]) -> Result<usize, Error> {
    let lfs = repo.lfs_paths(paths)?;
    let files: Vec<&str> = paths
        .iter()
        .map(String::as_str)
        .filter(|p| !lfs.contains(*p))
        .filter(|p| {
            std::fs::symlink_metadata(repo.root().join(p))
                .is_ok_and(|m| m.is_file() && m.len() <= PREWARM_MAX_FILE)
        })
        .collect();
    if files.len() < PREWARM_MIN {
        return Ok(0);
    }

    let shared_index = repo.cached_index()?;
    let workers = std::thread::available_parallelism()
        .map_or(1, std::num::NonZero::get)
        .clamp(1, 8)
        .min(files.len());
    let written = AtomicUsize::new(0);
    let next = AtomicUsize::new(0);

    git.run_stream_stdin(repo.root(), &["fast-import", "--quiet"], |stdin| {
        std::thread::scope(|s| {
            let (tx, rx) = mpsc::sync_channel::<Result<Vec<u8>, Error>>(32);
            for _ in 0..workers {
                let tx = tx.clone();
                let next_ref = &next;
                let files_ref = &files;
                let index_ref = &shared_index;
                s.spawn(move || {
                    let gix_repo = repo.gix();
                    let cache = match gix_repo.attributes_only(
                        index_ref,
                        gix::worktree::stack::state::attributes::Source::WorktreeThenIdMapping,
                    ) {
                        Ok(c) => c.detach(),
                        Err(e) => {
                            let _ = tx.send(Err(read_err(e)));
                            return;
                        }
                    };
                    let mut pipeline = match gix::filter::Pipeline::new(&gix_repo, cache) {
                        Ok(p) => p,
                        Err(e) => {
                            let _ = tx.send(Err(read_err(e)));
                            return;
                        }
                    };
                    loop {
                        let idx = next_ref.fetch_add(1, Ordering::Relaxed);
                        if idx >= files_ref.len() {
                            break;
                        }
                        match repo.worktree_as_git_with(&mut pipeline, index_ref, files_ref[idx]) {
                            Ok(Some(bytes)) => {
                                if tx.send(Ok(bytes)).is_err() {
                                    break;
                                }
                            }
                            Ok(None) => {}
                            Err(e) => {
                                let _ = tx.send(Err(e));
                                break;
                            }
                        }
                    }
                });
            }
            drop(tx);

            let mut buf = BufWriter::with_capacity(64 * 1024, stdin);
            for msg in rx {
                let blob = msg?;
                writeln!(buf, "blob\ndata {}", blob.len()).map_err(read_err)?;
                buf.write_all(&blob).map_err(read_err)?;
                buf.write_all(b"\n").map_err(read_err)?;
                written.fetch_add(1, Ordering::Relaxed);
            }
            buf.flush().map_err(read_err)?;
            Ok(())
        })
    })?;
    Ok(written.load(Ordering::Relaxed))
}
