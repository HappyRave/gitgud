use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use gix::ObjectId;
use rayon::prelude::*;
use serde::Serialize;

use crate::cli::GitCli;
use crate::diff::{commit_tree, is_binary_or_lfs};
use crate::repo::{
    Change, Error, Repo, Status, head_tree_or_empty, parents_of, read_err, rev_walk_excluding,
    short_oid,
};
use crate::task::Cancel;
use crate::undone_lines::PreparedStaged;

/// How many commits back from HEAD an undone change is looked for.
const LOOK_BACK: usize = 1000;
/// How many commits a file's lines are compared with, the newest ones.
const LINE_LOOK_BACK: usize = 20;
/// Bigger files are only compared whole.
const MAX_LINE_BYTES: usize = 16 * 1024 * 1024;

/// Staged files that take back what `commit` did to them: committing them undoes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Reversion {
    pub commit: String,
    pub short_id: String,
    pub subject: String,
    pub author: String,
    pub paths: Vec<String>,
}

struct Staged {
    path: String,
    /// HEAD's content, `None` for a new file.
    head: Option<ObjectId>,
    /// `None` for a deletion.
    blob: Option<ObjectId>,
}

/// A commit the staged files may undo.
struct Past {
    id: ObjectId,
    /// What it changed, as [`Repo::changed_paths`] has it.
    changed: Arc<str>,
    by_someone_else: bool,
}

impl Repo {
    /// What the staged files would undo, newest commit first. Of any commit: files that are
    /// exactly what they were before it, along with the files it had added. Of someone else's
    /// also some of its lines, or everything it added. Empty while a merge, rebase,
    /// cherry-pick or revert is stopped, where older versions are expected.
    ///
    /// # Errors
    /// [`Error::Read`] when the index or the history can't be read.
    pub fn staged_reversions(&self, status: &Status) -> Result<Vec<Reversion>, Error> {
        self.reversions_of(
            status
                .entries
                .iter()
                .filter(|e| {
                    matches!(
                        e.index,
                        Some(Change::Added | Change::Modified | Change::Deleted)
                    )
                })
                .map(|e| e.path.as_str()),
        )
    }

    /// As [`Repo::staged_reversions`], for what a commit made now would undo. The commit an
    /// `amend` replaces doesn't count.
    ///
    /// # Errors
    /// git's error, or as [`Repo::staged_reversions`].
    pub fn commits_undone(&self, git: &GitCli, amend: bool) -> Result<Vec<Reversion>, Error> {
        let staged = git.run(
            self.root(),
            &["diff", "--cached", "--name-only", "--no-renames", "-z"],
            None,
        )?;
        let mut found = self.reversions_of(staged.split('\0').filter(|p| !p.is_empty()))?;
        if amend && let Some(tip) = self.head_commit_message()? {
            found.retain(|r| r.commit != tip.id);
        }
        Ok(found)
    }

    fn reversions_of<'a>(
        &self,
        paths: impl Iterator<Item = &'a str>,
    ) -> Result<Vec<Reversion>, Error> {
        let repo = self.gix();
        let head = repo.head().map_err(read_err)?;
        let Some(tip) = head.id().map(gix::Id::detach) else {
            return Ok(Vec::new());
        };
        let mut left = self.staged(&repo, paths)?;
        if left.is_empty() || matches!(self.ensure_idle(), Err(Error::Refused(_))) {
            return Ok(Vec::new());
        }
        let past = self.past(&repo, tip)?;
        let mut undone: BTreeMap<usize, Vec<String>> = BTreeMap::new();
        for (at, commit) in past.iter().enumerate() {
            if left.is_empty() {
                break;
            }
            let hits = whole_files(&repo, commit, &left)?;
            if !hits.is_empty() {
                let paths = hits.iter().filter_map(|key| left.remove(key));
                undone.insert(at, paths.map(|staged| staged.path).collect());
            }
        }
        for (at, path) in some_lines(self, &past, &left)? {
            undone.entry(at).or_default().push(path);
        }
        undone
            .into_iter()
            .map(|(at, mut paths)| {
                paths.sort();
                let id = past[at].id;
                let commit = repo.find_commit(id).map_err(read_err)?;
                Ok(Reversion {
                    commit: id.to_string(),
                    short_id: short_oid(&id.to_string()),
                    subject: commit.message().map_err(read_err)?.summary().to_string(),
                    author: commit.author().map_err(read_err)?.name.to_string(),
                    paths,
                })
            })
            .collect()
    }

    /// The commits reachable from `tip`, newest first. Merges are left out: what one brought
    /// in is found at the commit that made it.
    fn past(&self, repo: &gix::Repository, tip: ObjectId) -> Result<Vec<Past>, Error> {
        let mut ids = Vec::new();
        for info in rev_walk_excluding(repo, tip, [])?.take(LOOK_BACK) {
            let info = info?;
            if info.parent_ids.len() < 2 {
                ids.push(info.id);
            }
        }
        let me = repo.config_snapshot().string("user.email");
        let changed = self.changed_paths(&ids, &Cancel::default())?;
        ids.into_iter()
            .zip(changed)
            .map(|(id, changed)| {
                let commit = repo.find_commit(id).map_err(read_err)?;
                let author = commit.author().map_err(read_err)?.email;
                let by_someone_else = me
                    .as_ref()
                    .is_none_or(|me| !me.eq_ignore_ascii_case(author));
                Ok(Past {
                    id,
                    changed,
                    by_someone_else,
                })
            })
            .collect()
    }

    /// The staged content of `paths` where it isn't HEAD's, by lowercased path, as
    /// [`Repo::changed_paths`] has them. Files moved elsewhere aren't deletions.
    fn staged<'a>(
        &self,
        repo: &gix::Repository,
        paths: impl Iterator<Item = &'a str>,
    ) -> Result<HashMap<String, Staged>, Error> {
        let index = self.cached_index()?;
        let tree = head_tree_or_empty(repo)?;
        let mut staged = HashMap::new();
        for path in paths {
            let blob = index.entry_by_path(path.into()).map(|e| e.id);
            let head = tree
                .lookup_entry_by_path(path)
                .map_err(read_err)?
                .map(|e| e.object_id());
            if head != blob {
                let path = path.to_owned();
                staged.insert(path.to_lowercase(), Staged { path, head, blob });
            }
        }
        let new: HashSet<ObjectId> = staged
            .values()
            .filter(|s| s.head.is_none())
            .filter_map(|s| s.blob)
            .collect();
        staged.retain(|_, s| s.blob.is_some() || s.head.is_none_or(|head| !new.contains(&head)));
        Ok(staged)
    }
}

/// The keys of the files in `left` that are what they were before `commit`.
fn whole_files(
    repo: &gix::Repository,
    commit: &Past,
    left: &HashMap<String, Staged>,
) -> Result<Vec<String>, Error> {
    let hits: Vec<&str> = commit
        .changed
        .lines()
        .filter(|p| left.contains_key(*p))
        .collect();
    let Some(before) = (!hits.is_empty())
        .then(|| tree_before(repo, commit.id))
        .transpose()?
        .flatten()
    else {
        return Ok(Vec::new());
    };
    let mut undone = Vec::new();
    let mut any_file = false;
    for key in hits {
        let then = before
            .lookup_entry_by_path(&left[key].path)
            .map_err(read_err)?
            .map(|e| e.object_id());
        if then == left[key].blob {
            any_file |= then.is_some();
            undone.push(key.to_owned());
        }
    }
    // Deletions alone are only a sign when they take back a whole commit of someone else's.
    let whole = commit.by_someone_else && undone.len() == commit.changed.lines().count();
    if !any_file && !whole {
        undone.clear();
    }
    Ok(undone)
}

fn tree_before(repo: &gix::Repository, id: ObjectId) -> Result<Option<gix::Tree<'_>>, Error> {
    let commit = repo.find_commit(id).map_err(read_err)?;
    match parents_of(repo, &commit)?.first() {
        Some(&parent) => commit_tree(repo, parent).map(Some),
        None => Ok(None),
    }
}

/// The files in `left` that take back lines of someone else's commit, with its place in `past`.
fn some_lines(
    repo: &Repo,
    past: &[Past],
    left: &HashMap<String, Staged>,
) -> Result<Vec<(usize, String)>, Error> {
    let mut touched: HashMap<&str, Vec<usize>> = left
        .iter()
        .filter(|(_, s)| s.head.is_some() && s.blob.is_some())
        .map(|(key, _)| (key.as_str(), Vec::new()))
        .collect();
    if touched.is_empty() {
        return Ok(Vec::new());
    }
    for (at, commit) in past.iter().enumerate().filter(|(_, c)| c.by_someone_else) {
        for path in commit.changed.lines() {
            if let Some(commits) = touched.get_mut(path)
                && commits.len() < LINE_LOOK_BACK
            {
                commits.push(at);
            }
        }
    }
    let found: Vec<Vec<(usize, String)>> = crate::sync::io_pool().install(|| {
        touched
            .into_par_iter()
            .filter(|(_, commits)| !commits.is_empty())
            .map(|(key, commits)| {
                let staged = &left[key];
                let undone = lines_undone(repo, past, &commits, staged)?;
                Ok(undone
                    .into_iter()
                    .map(|at| (at, staged.path.clone()))
                    .collect())
            })
            .collect::<Result<_, Error>>()
    })?;
    Ok(found.into_iter().flatten().collect())
}

/// Those of `commits`, places in `past`, that `staged` takes lines back from.
fn lines_undone(
    repo: &Repo,
    past: &[Past],
    commits: &[usize],
    staged: &Staged,
) -> Result<Vec<usize>, Error> {
    let gix = repo.gix();
    let text = |id: Option<ObjectId>| -> Result<Option<Vec<u8>>, Error> {
        let Some(id) = id else { return Ok(None) };
        let header = gix.find_header(id).map_err(read_err)?;
        if header.size() > MAX_LINE_BYTES as u64 {
            return Ok(None);
        }
        let bytes = repo.blob(id)?;
        Ok((!is_binary_or_lfs(&bytes)).then_some(bytes))
    };
    let (Some(head), Some(now)) = (text(staged.head)?, text(staged.blob)?) else {
        return Ok(Vec::new());
    };
    let prepared = PreparedStaged::new(&head, &now);
    let mut undone = Vec::new();
    for &at in commits {
        let id = past[at].id;
        let in_tree = |tree: gix::Tree<'_>| -> Result<Option<ObjectId>, Error> {
            Ok(tree
                .lookup_entry_by_path(&staged.path)
                .map_err(read_err)?
                .map(|e| e.object_id()))
        };
        let Some(before) = tree_before(&gix, id)? else {
            continue;
        };
        let (Some(before), Some(after)) = (
            text(in_tree(before)?)?,
            text(in_tree(commit_tree(&gix, id)?)?)?,
        ) else {
            continue;
        };
        if prepared.takes_back_from(&before, &after) {
            undone.push(at);
        }
    }
    Ok(undone)
}
