use std::collections::BTreeSet;
use std::sync::Arc;

use crate::cli::GitCli;
use crate::repo::{Error, Repo};
use crate::sync::lock;

#[derive(Default)]
struct UnpushedPathsCache(Option<(u64, Arc<BTreeSet<String>>)>);

/// The working copy's changed paths read from disk, for callers without a status at hand.
pub(super) fn worktree_paths(repo: &Repo) -> Result<Vec<String>, Error> {
    Ok(repo.status()?.entries.into_iter().map(|e| e.path).collect())
}

/// `worktree` (the working copy's changed paths) and the paths in local commits no
/// remote has.
pub(super) fn edited_paths(
    git: &GitCli,
    repo: &Repo,
    worktree: Vec<String>,
) -> Result<BTreeSet<String>, Error> {
    let mut out: BTreeSet<String> = worktree.into_iter().collect();
    // Without a remote, every commit would count as not pushed.
    if repo.primary_remote_url().is_some() && repo.gix().head_commit().is_ok() {
        out.extend(unpushed_paths(git, repo)?.iter().cloned());
    }
    Ok(out)
}

fn unpushed_paths(git: &GitCli, repo: &Repo) -> Result<Arc<BTreeSet<String>>, Error> {
    let key = repo.refs_key();
    let slot = repo.caches.get::<UnpushedPathsCache>();
    if let Some((k, paths)) = &lock(&slot).0
        && *k == key
    {
        return Ok(paths.clone());
    }
    let log = git.run(
        repo.root(),
        &[
            "log",
            "--branches",
            "--not",
            "--remotes",
            "--format=",
            "--name-only",
            "--no-renames",
            "-m",
            "-z",
        ],
        None,
    )?;
    let paths = Arc::new(
        log.split('\0')
            .filter(|p| !p.is_empty())
            .map(str::to_owned)
            .collect::<BTreeSet<_>>(),
    );
    lock(&slot).0 = Some((key, paths.clone()));
    Ok(paths)
}
