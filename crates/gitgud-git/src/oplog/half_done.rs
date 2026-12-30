use std::collections::HashSet;
use std::time::Duration;

use super::restore::{changed, entry_in};
use super::state::{HeadState, State};
use crate::cli::GitCli;
use crate::repo::{Error, Repo, read_err};

const SUBMODULE: u16 = 0o160_000;

/// Runs `f` again for about three seconds while it fails: a scanner or an editor holds a
/// file for less.
pub(super) fn patiently<T>(mut f: impl FnMut() -> Result<T, Error>) -> Result<T, Error> {
    for delay in [50, 100, 200, 400, 800, 1600] {
        if let Ok(value) = f() {
            return Ok(value);
        }
        std::thread::sleep(Duration::from_millis(delay));
    }
    f()
}

/// What to say when `action` ran, or failed with `error`, and its files can't be checked.
pub(super) fn unchecked(
    repo: &Repo,
    action: &str,
    paths: &[String],
    error: Option<Error>,
    look: &Error,
) -> Error {
    let unreadable = paths.iter().find(|path| {
        std::fs::File::open(repo.root().join(path))
            .is_err_and(|e| e.kind() != std::io::ErrorKind::NotFound)
    });
    let why = match unreadable {
        Some(path) => format!("another program keeps {path} from being read"),
        None => look.to_string(),
    };
    let start = match error {
        Some(error) => format!("{error}\nIt may have stopped halfway"),
        None => format!("\"{action}\" ran, but some files may still be at the old version"),
    };
    Error::Refused(format!(
        "{start}: {why}. Close that program, then review the changes before committing"
    ))
}

/// Those of `paths` that were as HEAD had them in `before` and aren't in `after`: git was
/// writing them when it failed.
pub(super) fn left_changed(
    repo: &Repo,
    before: &State,
    after: &State,
    paths: &[String],
) -> Result<Vec<String>, Error> {
    let (Some(then), Some(now)) = (&before.worktree, &after.worktree) else {
        return Ok(Vec::new());
    };
    let (Some(old), Some(new)) = (head_tree(repo, before)?, head_tree(repo, after)?) else {
        return Ok(Vec::new());
    };
    if *now == new {
        return Ok(Vec::new());
    }
    let left = changed(repo, paths, now, &new)?;
    let edited: HashSet<String> = changed(repo, &left, then, &old)?.into_iter().collect();
    let mut clean = Vec::new();
    for path in left {
        // git leaves submodules where they are, so they are no sign of trouble.
        if !edited.contains(&path)
            && !entry_in(repo, now, &path)?.is_some_and(|(_, mode)| mode == SUBMODULE)
        {
            clean.push(path);
        }
    }
    Ok(clean)
}

/// A file git left at `before`'s version on its way to `after`'s HEAD.
pub(super) struct LeftBehind {
    pub path: String,
    /// Another one, that something else than git wrote meanwhile.
    pub saved: Option<String>,
}

/// Looks for a file git should have rewritten but didn't: `git switch` calls it a success
/// when a file can't be replaced, and an abort when one can't be deleted. `tracked`: the
/// files `before`'s index had, when a merge, rebase... was in progress.
pub(super) fn left_behind(
    repo: &Repo,
    before: &State,
    after: &State,
    paths: &[String],
    tracked: &HashSet<String>,
) -> Result<Option<LeftBehind>, Error> {
    let (Some(then), Some(now)) = (&before.worktree, &after.worktree) else {
        return Ok(None);
    };
    if after.in_progress() {
        return Ok(None);
    }
    let mut left = undeleted(repo, now, after, paths, tracked)?;
    if tip(before) != tip(after) {
        left.extend(left_changed(repo, before, after, paths)?);
    }
    let rewritten: HashSet<String> = changed(repo, &left, then, now)?.into_iter().collect();
    let Some(path) = left.into_iter().find(|path| !rewritten.contains(path)) else {
        return Ok(None);
    };
    let saved = match head_tree(repo, after)? {
        Some(new) => changed(repo, &changed(repo, paths, now, &new)?, then, now)?.pop(),
        None => None,
    };
    Ok(Some(LeftBehind { path, saved }))
}

/// The `tracked` ones of `paths` that `after`'s HEAD doesn't have, still in the work tree `now`.
fn undeleted(
    repo: &Repo,
    now: &str,
    after: &State,
    paths: &[String],
    tracked: &HashSet<String>,
) -> Result<Vec<String>, Error> {
    if tracked.is_empty() {
        return Ok(Vec::new());
    }
    let Some(new) = head_tree(repo, after)? else {
        return Ok(Vec::new());
    };
    let mut left = Vec::new();
    for path in changed(repo, paths, now, &new)? {
        if tracked.contains(&path)
            && entry_in(repo, &new, &path)?.is_none()
            && entry_in(repo, now, &path)?.is_some_and(|(_, mode)| mode != SUBMODULE)
        {
            left.push(path);
        }
    }
    Ok(left)
}

/// One of `paths` whose content on disk git has in no version. What git writes, it has:
/// something else saved that file.
pub(super) fn unknown_to_git(
    repo: &Repo,
    git: &GitCli,
    paths: &[String],
) -> Result<Option<String>, Error> {
    let files: Vec<&String> = paths
        .iter()
        .filter(|path| {
            std::fs::symlink_metadata(repo.root().join(path))
                .is_ok_and(|meta| meta.is_file() && meta.len() > 0)
        })
        .collect();
    if files.is_empty() {
        return Ok(None);
    }
    const MAX_CHUNK_BYTES: usize = 24_000;
    let gix = repo.gix();
    let mut i = 0;
    while i < files.len() {
        let mut args = vec!["hash-object", "--"];
        let mut bytes = 0usize;
        let start = i;
        while i < files.len() && (i == start || bytes + files[i].len() < MAX_CHUNK_BYTES) {
            bytes += files[i].len() + 1;
            args.push(files[i].as_str());
            i += 1;
        }
        let ids = git.run(repo.root(), &args, None)?;
        for (path, id) in files[start..i].iter().zip(ids.lines()) {
            let id = gix::ObjectId::from_hex(id.trim().as_bytes()).map_err(read_err)?;
            if !gix.has_object(id) {
                return Ok(Some((*path).clone()));
            }
        }
    }
    Ok(None)
}

fn tip(state: &State) -> Option<&str> {
    match &state.head {
        HeadState::Branch { tip, .. } => tip.as_deref(),
        HeadState::Detached { id } => Some(id),
    }
}

/// The tree of `state`'s HEAD, `None` before the first commit.
fn head_tree(repo: &Repo, state: &State) -> Result<Option<String>, Error> {
    let Some(tip) = tip(state) else {
        return Ok(None);
    };
    let id = gix::ObjectId::from_hex(tip.as_bytes()).map_err(read_err)?;
    let gix = repo.gix();
    let commit = gix.find_commit(id).map_err(read_err)?;
    Ok(Some(commit.tree_id().map_err(read_err)?.to_string()))
}
