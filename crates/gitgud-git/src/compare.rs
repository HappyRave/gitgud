use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::change_stats::{FileStat, modified_in, side_stats, untracked_stat};
use crate::cli::GitCli;
use crate::diff::{
    DiffBlob, FileChange, FileDiff, MAX_DIFF_BYTES, blob_at, blob_at_bounded, file_diff_bounded,
    find_commit, tree_files,
};
use crate::repo::{Change, Error, Repo, read_err};
use crate::worktree::Versions;

/// Commits listed per side; the count says how many there are in all.
pub const LISTED_COMMITS: usize = 500;

/// One side of a comparison (R12-B).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Point {
    /// A branch, tag, stash (`stash@{0}`), commit id or anything `rev-parse` takes.
    Rev { rev: String },
    /// The files on disk, uncommitted changes included.
    Worktree,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum Mode {
    /// What B brings: B against where A and B split (`git diff A...B`).
    Brings,
    /// The two snapshots against each other (`git diff A B`).
    Snapshot,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CompareCommit {
    pub id: String,
    pub short_id: String,
    pub subject: String,
    pub author: String,
    pub time: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CommitList {
    /// All commits only on this side (merges left out).
    pub count: u32,
    /// The newest [`LISTED_COMMITS`] of them.
    pub commits: Vec<CompareCommit>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Comparison {
    /// A's commit (HEAD's for the working copy).
    pub a: String,
    pub b: String,
    /// Where A and B split; `None` when they share no history.
    pub base: Option<String>,
    /// The mode used: `Snapshot` when `Brings` can't apply (no shared history, or a working
    /// copy on the A side).
    pub mode: Mode,
    /// The commit the "before" versions come from: the base (brings) or A (snapshot).
    pub from: String,
    pub only_a: CommitList,
    pub only_b: CommitList,
    /// Sorted by path, no rename detection.
    pub files: Vec<FileChange>,
}

/// Compares `a` with `b` in `mode`. `untracked` lists the work tree's untracked files,
/// read only when a side is the working copy.
///
/// # Errors
/// [`Error::Refused`] for a side that isn't a commit here, else git / read failures.
pub fn compare(
    git: &GitCli,
    repo: &Repo,
    a: &Point,
    b: &Point,
    mode: Mode,
    untracked: &[String],
) -> Result<Comparison, Error> {
    let a_id = commit_of(git, repo, a)?;
    let b_id = commit_of(git, repo, b)?;
    let base = repo.merge_base(git, &a_id, &b_id)?;
    let mode = match (mode, &base, a) {
        (Mode::Brings, Some(_), Point::Rev { .. }) => Mode::Brings,
        _ => Mode::Snapshot,
    };
    let from = match (mode, &base) {
        (Mode::Brings, Some(base)) => base.clone(),
        _ => a_id.clone(),
    };
    let files = changes(git, repo, (a, &from), (b, &b_id), untracked)?;
    Ok(Comparison {
        only_a: commits(git, repo, &b_id, &a_id)?,
        only_b: commits(git, repo, &a_id, &b_id)?,
        a: a_id,
        b: b_id,
        base,
        mode,
        from,
        files,
    })
}

/// Files changed from one side to the other; each side comes with its commit (unused for the work tree).
fn changes(
    git: &GitCli,
    repo: &Repo,
    (from, from_id): (&Point, &str),
    (to, to_id): (&Point, &str),
    untracked: &[String],
) -> Result<Vec<FileChange>, Error> {
    match (from, to) {
        (Point::Worktree, Point::Worktree) => Ok(Vec::new()),
        (_, Point::Worktree) => worktree_changes(git, repo, from_id, untracked),
        (Point::Worktree, _) => Ok(worktree_changes(git, repo, to_id, untracked)?
            .into_iter()
            .map(|f| FileChange {
                change: reversed(f.change),
                ..f
            })
            .collect()),
        _ => tree_changes(repo, from_id, to_id),
    }
}

/// [`FileStat`]s of the files changed between `from` and `to`. LFS files are left out.
///
/// # Errors
/// [`Error::Refused`] for a side that isn't a commit here, else git's error.
pub fn stats(
    git: &GitCli,
    repo: &Repo,
    from: &Point,
    to: &Point,
    untracked: &[String],
) -> Result<Vec<FileStat>, Error> {
    let from_id = commit_of(git, repo, from)?;
    let to_id = commit_of(git, repo, to)?;
    let files = changes(git, repo, (from, &from_id), (to, &to_id), untracked)?;
    let modified = modified_in(repo, &files)?;
    let root = repo.root();
    let (worktree_side, reversed) = match (from, to) {
        (Point::Worktree, Point::Worktree) => return Ok(Vec::new()),
        (_, Point::Worktree) => (
            side_stats(git, root, &["diff"], &[&from_id], &modified, None)?,
            false,
        ),
        (Point::Worktree, _) => (
            side_stats(git, root, &["diff", "-R"], &[&to_id], &modified, None)?,
            true,
        ),
        _ => {
            return side_stats(
                git,
                root,
                &["diff-tree", "-r", "--no-commit-id"],
                &[&from_id, &to_id],
                &modified,
                None,
            );
        }
    };
    let mut stats = worktree_side;
    // git diff leaves untracked files out.
    let seen: HashSet<String> = stats.iter().map(|s| s.path.clone()).collect();
    let untracked: HashSet<&str> = untracked.iter().map(String::as_str).collect();
    for f in files
        .iter()
        .filter(|f| untracked.contains(f.path.as_str()) && !seen.contains(&f.path))
    {
        if let Some(mut stat) = untracked_stat(root, &f.path) {
            if reversed {
                std::mem::swap(&mut stat.added, &mut stat.removed);
            }
            stats.push(stat);
        }
    }
    Ok(stats)
}

/// The text diff of `path` between `from` (a commit) and `to`, as [`Comparison`] describes them.
///
/// # Errors
/// [`Error::Read`] when neither side has `path`.
pub fn file_diff(
    repo: &Repo,
    from: &Point,
    to: &Point,
    path: &str,
    ignore_whitespace: bool,
) -> Result<FileDiff, Error> {
    let gix = repo.gix();
    let read = |p: &Point| -> Result<Option<DiffBlob>, Error> {
        match p {
            Point::Rev { rev } => {
                let id = gix.rev_parse_single(rev.as_str()).map_err(read_err)?;
                let commit = id
                    .object()
                    .map_err(read_err)?
                    .peel_to_commit()
                    .map_err(read_err)?;
                blob_at_bounded(&gix, &commit, path, MAX_DIFF_BYTES)
            }
            Point::Worktree => {
                if let Ok(full) = crate::paths::work_tree_path(repo.root(), path)
                    && let Ok(meta) = std::fs::symlink_metadata(&full)
                    && meta.is_file()
                    && meta.len() > MAX_DIFF_BYTES as u64
                    && !repo.lfs_paths(&[path.to_owned()])?.contains(path)
                {
                    return Ok(Some(DiffBlob::TooBig(meta.len())));
                }
                repo.worktree_as_git(&gix, path)
                    .map(|opt| opt.map(DiffBlob::Bytes))
            }
        }
    };
    let old = read(from)?;
    let new = read(to)?;
    if old.is_none() && new.is_none() {
        return Err(Error::Read(format!("{path} is on neither side")));
    }
    Ok(file_diff_bounded(
        Some(repo),
        path,
        old.as_ref(),
        new.as_ref(),
        ignore_whitespace,
    ))
}

/// Makes the working copy's `path` what it is at `rev`, staged: B's version, or gone when
/// `rev` doesn't have it.
///
/// # Errors
/// Git's error.
pub fn take_version(git: &GitCli, repo: &Repo, rev: &str, path: &str) -> Result<(), Error> {
    let full = crate::paths::work_tree_path(repo.root(), path)?;
    let id = commit_of(
        git,
        repo,
        &Point::Rev {
            rev: rev.to_owned(),
        },
    )?;
    let gix = repo.gix();
    let commit = find_commit(&gix, &id)?;
    let tree = commit.tree().map_err(read_err)?;
    match tree.lookup_entry_by_path(path).map_err(read_err)? {
        Some(e) if e.mode().is_tree() => Err(Error::Refused(format!("{path} is a directory"))),
        Some(e) if e.mode().is_commit() => {
            let cacheinfo = format!("160000,{},{path}", e.object_id());
            git.run(
                repo.root(),
                &["update-index", "--add", "--cacheinfo", &cacheinfo],
                None,
            )
            .map(drop)
        }
        Some(_) => repo.with_paths(git, &["checkout", &id], &[path]),
        None => {
            repo.with_paths(git, &["rm", "-q", "-f", "--ignore-unmatch"], &[path])?;
            if std::fs::symlink_metadata(&full).is_ok() {
                crate::paths::remove_worktree_path(&full).map_err(read_err)?;
            }
            Ok(())
        }
    }
}

pub fn versions(repo: &Repo, from: &Point, to: &Point, path: &str) -> Result<Versions, Error> {
    let gix = repo.gix();
    let read = |p: &Point| -> Result<Option<Vec<u8>>, Error> {
        match p {
            Point::Rev { rev } => {
                let id = gix.rev_parse_single(rev.as_str()).map_err(read_err)?;
                let commit = id
                    .object()
                    .map_err(read_err)?
                    .peel_to_commit()
                    .map_err(read_err)?;
                blob_at(&gix, &commit, path)
            }
            Point::Worktree => repo.worktree_as_git(&gix, path),
        }
    };
    let v = Versions {
        old: read(from)?,
        new: read(to)?,
    };
    if v.old.is_none() && v.new.is_none() {
        return Err(Error::Read(format!("{path} is on neither side")));
    }
    Ok(v)
}

/// The commit a side stands for; the working copy stands on HEAD.
fn commit_of(git: &GitCli, repo: &Repo, p: &Point) -> Result<String, Error> {
    let rev = match p {
        Point::Rev { rev } => rev.as_str(),
        Point::Worktree => "HEAD",
    };
    repo.resolve_commit(git, rev)
}

/// Commits on `to` that aren't on `from`, newest first.
fn commits(git: &GitCli, repo: &Repo, from: &str, to: &str) -> Result<CommitList, Error> {
    if from == to {
        return Ok(CommitList {
            count: 0,
            commits: Vec::new(),
        });
    }
    let range = format!("{from}..{to}");
    let count: u32 = git
        .run(
            repo.root(),
            &["rev-list", "--count", "--no-merges", &range],
            None,
        )?
        .trim()
        .parse()
        .map_err(|_| Error::Read("unexpected rev-list --count output".into()))?;
    let limit = format!("-n{LISTED_COMMITS}");
    let out = git.run(
        repo.root(),
        &[
            "log",
            "--no-merges",
            &limit,
            "--format=%H%x1f%h%x1f%an%x1f%at%x1f%s%x1e",
            &range,
        ],
        None,
    )?;
    let commits = out
        .split('\x1e')
        .map(str::trim)
        .filter(|r| !r.is_empty())
        .map(|r| {
            let f: Vec<&str> = r.splitn(5, '\x1f').collect();
            let [id, short, author, time, subject] = f[..] else {
                return Err(Error::Read(format!("unexpected git log output: {r:?}")));
            };
            Ok(CompareCommit {
                id: id.to_owned(),
                short_id: short.to_owned(),
                subject: subject.to_owned(),
                author: author.to_owned(),
                time: time
                    .parse()
                    .map_err(|_| Error::Read(format!("bad commit time {time:?}")))?,
            })
        })
        .collect::<Result<_, _>>()?;
    Ok(CommitList { count, commits })
}

fn tree_changes(repo: &Repo, from: &str, to: &str) -> Result<Vec<FileChange>, Error> {
    let gix = repo.gix();
    let old = find_commit(&gix, from)?.tree().map_err(read_err)?;
    let new = find_commit(&gix, to)?.tree().map_err(read_err)?;
    tree_files(&gix, &old, &new)
}

/// The work tree (tracked changes and untracked files) against commit `from`.
fn worktree_changes(
    git: &GitCli,
    repo: &Repo,
    from: &str,
    untracked: &[String],
) -> Result<Vec<FileChange>, Error> {
    let out = git.run(
        repo.root(),
        &["diff", "--no-renames", "--name-status", "-z", from, "--"],
        None,
    )?;
    let mut parts = out.split('\0').filter(|p| !p.is_empty());
    let mut files = Vec::new();
    while let (Some(status), Some(path)) = (parts.next(), parts.next()) {
        let change = match status.chars().next() {
            Some('A') => Change::Added,
            Some('D') => Change::Deleted,
            Some('T') => Change::TypeChange,
            Some('M' | 'U') => Change::Modified,
            _ => {
                return Err(Error::Read(format!(
                    "unexpected git diff status {status:?}"
                )));
            }
        };
        files.push(FileChange {
            path: path.to_owned(),
            change,
        });
    }
    let gix = repo.gix();
    let from_commit = find_commit(&gix, from)?;
    let untracked_set: HashSet<&str> = untracked.iter().map(String::as_str).collect();
    files.retain(|f| !untracked_set.contains(f.path.as_str()));
    let mut pipeline = None;
    for path in untracked {
        let Some(old) = blob_at(&gix, &from_commit, path)? else {
            files.push(FileChange {
                path: path.clone(),
                change: Change::Added,
            });
            continue;
        };
        let (pipeline, index) = match &mut pipeline {
            Some(p) => p,
            None => pipeline.insert(gix.filter_pipeline(None).map_err(read_err)?),
        };
        if repo.worktree_as_git_with(pipeline, index, path)?.as_ref() != Some(&old) {
            files.push(FileChange {
                path: path.clone(),
                change: Change::Modified,
            });
        }
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    files.dedup_by(|a, b| a.path == b.path);
    Ok(files)
}

fn reversed(c: Change) -> Change {
    match c {
        Change::Added => Change::Deleted,
        Change::Deleted => Change::Added,
        other => other,
    }
}
