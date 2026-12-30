use std::borrow::Cow;
use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::path::Path;

use base64::Engine as _;
use serde::{Deserialize, Serialize};

use super::branch_config::{self, BranchValue};
use super::{Entry, OpLog};
use crate::branches::local_branches;
use crate::cli::GitCli;
use crate::index_copy::read_index_copy;
use crate::paths::read_present;
use crate::proposals::Review;
use crate::repo::{Error, Repo, read_err};
use crate::snapshot::Snapshots;

/// The files that make a merge or sequencer op "in progress", relative to the git dir.
const MERGE_FILES: [&str; 8] = [
    "MERGE_HEAD",
    "MERGE_MSG",
    "MERGE_MODE",
    "CHERRY_PICK_HEAD",
    "REVERT_HEAD",
    "gitgud/merge.json",
    "gitgud/rebase.json",
    "gitgud/sequencer.json",
];

/// git's folders for a rebase or sequencer op in progress; their files are kept like [`MERGE_FILES`].
const MERGE_DIRS: [&str; 3] = ["rebase-merge", "rebase-apply", "sequencer"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub(super) enum MergeContent {
    Text(String),
    Bytes { base64: String },
}

impl MergeContent {
    fn from_bytes(bytes: Vec<u8>) -> Self {
        match String::from_utf8(bytes) {
            Ok(text) => Self::Text(text),
            Err(err) => Self::Bytes {
                base64: base64::engine::general_purpose::STANDARD.encode(err.into_bytes()),
            },
        }
    }

    fn as_bytes(&self) -> Result<Cow<'_, [u8]>, Error> {
        match self {
            Self::Text(text) => Ok(Cow::Borrowed(text.as_bytes())),
            Self::Bytes { base64 } => base64::engine::general_purpose::STANDARD
                .decode(base64)
                .map(Cow::Owned)
                .map_err(read_err),
        }
    }

    fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text.as_str()),
            Self::Bytes { .. } => None,
        }
    }

    pub(super) fn trimmed_marker(&self) -> Self {
        match self {
            Self::Text(text) => Self::Text(text.trim().to_owned()),
            Self::Bytes { base64 } => Self::Bytes {
                base64: base64.clone(),
            },
        }
    }
}

/// What the op log keeps of the repo on one side of an action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct State {
    pub(super) head: HeadState,
    /// File in the op-log folder holding the index; `None` when there was none.
    pub(super) index: Option<String>,
    /// Snapshot tree of the work tree, for destructive actions only.
    #[serde(default)]
    pub(super) worktree: Option<String>,
    /// git's files for a merge/rebase/sequencer op in progress (`MERGE_HEAD`...),
    /// so undo can put an operation back into, or out of, progress.
    #[serde(default)]
    pub(super) merge: Vec<(String, MergeContent)>,
    /// During a rebase HEAD is detached: the branch being rebased (full ref) and its tip.
    #[serde(default)]
    pub(super) rebasing: Option<(String, Option<String>)>,
    /// Every local branch (full ref) and its tip, sorted, so actions that move
    /// other branches (`rebase --update-refs`, rename, create) undo them too.
    #[serde(default)]
    pub(super) branches: Vec<(String, String)>,
    /// The config (upstream...) of the branches the action created or deleted.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) branch_config: Vec<BranchValue>,
    /// `refs/stash` tip OID, saved when present.
    #[serde(default)]
    pub(super) stash_ref: Option<String>,
    /// Contents of `.git/logs/refs/stash` so stash stack entries survive undo/redo.
    #[serde(default)]
    pub(super) stash_log: Option<String>,
    /// The review of the proposal the action approves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) review: Option<Review>,
}

impl State {
    /// Whether git is in the middle of a merge, rebase, cherry-pick or revert. Messages and
    /// gitgud's own records can outlive one that ended in a terminal.
    pub(super) fn in_progress(&self) -> bool {
        self.merge.iter().any(|(name, _)| {
            ["MERGE_HEAD", "CHERRY_PICK_HEAD", "REVERT_HEAD"].contains(&name.as_str())
                || MERGE_DIRS
                    .iter()
                    .any(|dir| name.split('/').next() == Some(*dir))
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(super) enum HeadState {
    /// HEAD on a branch (full ref name); `tip` is `None` before its first commit.
    Branch {
        name: String,
        tip: Option<String>,
    },
    Detached {
        id: String,
    },
}

impl OpLog {
    pub(super) fn capture(
        &self,
        repo: &Repo,
        snapshot: Option<(&GitCli, &[String])>,
    ) -> Result<State, Error> {
        let copy = read_index_copy(&self.git_dir.join("index"), repo.gix().object_hash())?
            .map(|bytes| self.files.store_index(&bytes))
            .transpose()?;
        let worktree = snapshot
            .map(|(git, paths)| Snapshots::for_repo(repo).take_scoped(repo, git, paths))
            .transpose()?;
        let merge = self.merge_files()?;
        let rebase_head = merge
            .iter()
            .find(|(n, _)| n == "rebase-merge/head-name" || n == "rebase-apply/head-name")
            .and_then(|(_, content)| content.as_text());
        let rebasing = match rebase_head {
            Some(name) => {
                let name = name.trim().to_owned();
                let tip = branch_tip(repo, &name)?;
                Some((name, tip))
            }
            None => None,
        };
        Ok(State {
            head: head_state(repo)?,
            index: copy,
            worktree,
            merge,
            rebasing,
            branches: branch_tips(repo)?,
            branch_config: branch_config::read(repo)?,
            stash_ref: branch_tip(repo, "refs/stash")?,
            stash_log: stash_log(repo)?,
            review: None,
        })
    }

    pub(super) fn merge_files(&self) -> Result<Vec<(String, MergeContent)>, Error> {
        let mut found = Vec::new();
        for name in MERGE_FILES {
            if let Some(bytes) = read_present(&self.git_dir.join(name))? {
                found.push((name.to_owned(), MergeContent::from_bytes(bytes)));
            }
        }
        let mut files = Vec::new();
        for dir_name in MERGE_DIRS {
            walk_merge_dir(&self.git_dir.join(dir_name), dir_name, &mut files)?;
        }
        files.sort_by(|a, b| a.0.cmp(&b.0));
        found.extend(files);
        Ok(found)
    }

    pub(super) fn restore_merge_files(&self, to: &State) -> Result<(), Error> {
        for name in MERGE_FILES {
            let path = self.git_dir.join(name);
            match to.merge.iter().find(|(n, _)| n == name) {
                Some((_, content)) => {
                    let bytes = content.as_bytes()?;
                    crate::atomic_file::write_atomic(&path, &bytes, true).map_err(read_err)?;
                }
                None => match fs::remove_file(&path) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(read_err(e)),
                    _ => {}
                },
            }
        }
        let pid = std::process::id();
        for dir_name in MERGE_DIRS {
            let dir = self.git_dir.join(dir_name);
            let prefix = format!("{dir_name}/");
            let entries: Vec<_> = to
                .merge
                .iter()
                .filter_map(|(n, c)| n.strip_prefix(&prefix).map(|rel| (rel, c)))
                .collect();
            if entries.is_empty() {
                match fs::remove_dir_all(&dir) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(read_err(e)),
                    _ => {}
                }
                continue;
            }
            let tmp_dir = self.git_dir.join(format!("{dir_name}.gitgud-tmp-{pid}"));
            let old_dir = self.git_dir.join(format!("{dir_name}.gitgud-old-{pid}"));
            for stale in [&tmp_dir, &old_dir] {
                match fs::remove_dir_all(stale) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(read_err(e)),
                    _ => {}
                }
            }
            let write_staged = || -> Result<(), Error> {
                fs::create_dir_all(&tmp_dir).map_err(read_err)?;
                for (rel, content) in entries {
                    let bytes = content.as_bytes()?;
                    let target = rel
                        .split('/')
                        .fold(tmp_dir.clone(), |acc, part| acc.join(part));
                    crate::atomic_file::write_atomic(&target, &bytes, true).map_err(read_err)?;
                }
                let had_dir = dir.exists();
                if had_dir {
                    crate::atomic_file::rename_with_retry(&dir, &old_dir).map_err(read_err)?;
                }
                if let Err(err) = crate::atomic_file::rename_with_retry(&tmp_dir, &dir) {
                    if had_dir {
                        let _ = crate::atomic_file::rename_with_retry(&old_dir, &dir);
                    }
                    return Err(read_err(err));
                }
                if had_dir {
                    let _ = fs::remove_dir_all(&old_dir);
                }
                Ok(())
            };
            if let Err(err) = write_staged() {
                let _ = fs::remove_dir_all(&tmp_dir);
                return Err(err);
            }
        }
        Ok(())
    }
}

fn walk_merge_dir(
    dir: &Path,
    rel_prefix: &str,
    out: &mut Vec<(String, MergeContent)>,
) -> Result<(), Error> {
    let read = match fs::read_dir(dir) {
        Ok(read) => read,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(read_err(e)),
    };
    for entry in read {
        let entry = entry.map_err(read_err)?;
        let ft = entry.file_type().map_err(read_err)?;
        let rel = format!("{rel_prefix}/{}", entry.file_name().to_string_lossy());
        if ft.is_file() {
            let bytes = fs::read(entry.path()).map_err(read_err)?;
            out.push((rel, MergeContent::from_bytes(bytes)));
        } else if ft.is_dir() {
            walk_merge_dir(&entry.path(), &rel, out)?;
        }
    }
    Ok(())
}

/// Branches an entry moved, created or deleted.
fn moved_branches(entry: &Entry) -> Vec<String> {
    let mut names: Vec<String> = entry
        .before
        .branches
        .iter()
        .chain(&entry.after.branches)
        .map(|(n, _)| n.clone())
        .collect();
    names.sort();
    names.dedup();
    names.retain(|n| tip_in(&entry.before, n) != tip_in(&entry.after, n));
    names
}

/// The [`moved_branches`] undo and redo may move: another worktree's branch belongs to
/// whoever works there, and moved on its own.
///
/// # Errors
/// [`Error::Refused`] when `entry` renamed one.
pub(super) fn branches_to_move(repo: &Repo, entry: &Entry) -> Result<Vec<String>, Error> {
    if moved_branches(entry).is_empty() {
        return Ok(Vec::new());
    }
    movable_branches(entry, &branches_elsewhere(repo)?)
}

/// As [`branches_to_move`], with the branches checked out `elsewhere`.
pub(super) fn movable_branches(
    entry: &Entry,
    elsewhere: &HashSet<String>,
) -> Result<Vec<String>, Error> {
    let mut moved = moved_branches(entry);
    let (before, after) = (&entry.before, &entry.after);
    let is_new = |name: &String| tip_in(before, name).is_none();
    for name in moved.iter().filter(|n| elsewhere.contains(*n) && is_new(n)) {
        let renamed = |old: &&String| {
            tip_in(after, old).is_none() && tip_in(before, old) == tip_in(after, name)
        };
        if moved.iter().any(|old| renamed(&old)) {
            let short = name.strip_prefix("refs/heads/").unwrap_or(name);
            return Err(Error::Refused(format!(
                "\"{}\" can't be taken back: {short} is checked out in another worktree",
                entry.action
            )));
        }
    }
    moved.retain(|name| !elsewhere.contains(name));
    Ok(moved)
}

/// The branches the repo's other worktrees are on.
pub(super) fn branches_elsewhere(repo: &Repo) -> Result<HashSet<String>, Error> {
    let gix = repo.gix();
    let mut names = HashSet::new();
    for worktree in gix.worktrees_including_main().map_err(read_err)? {
        let worktree = worktree.map_err(read_err)?;
        if worktree.git_dir() != gix.git_dir()
            && let Some(name) = worktree.head().map_err(read_err)?.referent_name()
        {
            names.insert(name.as_bstr().to_string());
        }
    }
    Ok(names)
}

pub(super) fn tip_in<'a>(state: &'a State, name: &str) -> Option<&'a str> {
    state
        .branches
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, t)| t.as_str())
}

pub(super) fn head_state(repo: &Repo) -> Result<HeadState, Error> {
    let gix = repo.gix();
    let head = gix.head().map_err(read_err)?;
    Ok(match head.detach_repo() {
        gix::HeadOwned::Symbolic(r) => HeadState::Branch {
            name: r.name.as_bstr().to_string(),
            tip: r.target.try_id().map(|id| id.to_hex().to_string()),
        },
        gix::HeadOwned::Unborn(name) => HeadState::Branch {
            name: name.as_bstr().to_string(),
            tip: None,
        },
        gix::HeadOwned::Detached { target, .. } => HeadState::Detached {
            id: target.to_string(),
        },
    })
}

pub(super) fn branch_tip(repo: &Repo, name: &str) -> Result<Option<String>, Error> {
    let gix = repo.gix();
    Ok(gix
        .try_find_reference(name)
        .map_err(read_err)?
        .and_then(|r| r.target().try_id().map(|id| id.to_hex().to_string())))
}

pub(super) fn branch_tips(repo: &Repo) -> Result<Vec<(String, String)>, Error> {
    Ok(local_branches(&repo.gix())?
        .into_iter()
        .map(|b| (b.full.as_bstr().to_string(), b.tip.to_hex().to_string()))
        .collect())
}

pub(super) fn stash_log(repo: &Repo) -> Result<Option<String>, Error> {
    match fs::read_to_string(repo.gix().common_dir().join("logs/refs/stash")) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(read_err(e)),
    }
}

pub(super) fn parse_index(
    bytes: &[u8],
    hash_kind: gix::hash::Kind,
) -> Result<gix::index::State, Error> {
    if bytes.is_empty() {
        return Ok(gix::index::State::new(hash_kind));
    }
    gix::index::State::from_bytes(
        bytes,
        filetime::FileTime::zero(),
        hash_kind,
        Default::default(),
    )
    .map(|(state, _)| state)
    .map_err(read_err)
}

/// The paths staged differently in `then` and `now`, each with the blob `then` had.
pub(super) fn index_changes(
    then: &[u8],
    now: &[u8],
    hash_kind: gix::hash::Kind,
) -> Result<Vec<(String, Option<String>)>, Error> {
    let (then, now) = (parse_index(then, hash_kind)?, parse_index(now, hash_kind)?);
    Ok(staged_differently(&then, &now)
        .into_iter()
        .map(|path| {
            let blob = then.entry_by_path_and_stage(path, gix::index::entry::Stage::Unconflicted);
            (path.to_string(), blob.map(|e| e.id.to_string()))
        })
        .collect())
}

/// The paths staged differently in `then` and `now`, sorted.
pub(super) fn staged_differently<'a>(
    then: &'a gix::index::State,
    now: &'a gix::index::State,
) -> BTreeSet<&'a gix::bstr::BStr> {
    fn staged(index: &gix::index::State) -> HashSet<(&gix::bstr::BStr, gix::ObjectId, u32, u32)> {
        index
            .entries()
            .iter()
            .map(|e| (e.path(index), e.id, e.mode.bits(), e.stage_raw()))
            .collect()
    }
    staged(then)
        .symmetric_difference(&staged(now))
        .map(|(path, ..)| *path)
        .collect()
}

/// What an index stages, ignoring the stat data `git status` rewrites.
pub fn index_entries(
    bytes: &[u8],
    hash_kind: gix::hash::Kind,
) -> Result<Vec<(String, String, u32, u32)>, Error> {
    let file = parse_index(bytes, hash_kind)?;
    Ok(file
        .entries()
        .iter()
        .map(|e| {
            (
                e.path(&file).to_string(),
                e.id.to_string(),
                e.mode.bits(),
                e.stage_raw(),
            )
        })
        .collect())
}
