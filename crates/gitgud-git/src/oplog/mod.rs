mod lfs_usage;
mod restore;

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use base64::Engine as _;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::branches::local_branches;
use crate::cli::GitCli;
use crate::clock::now_secs;
use crate::oplog_files::{OpLogFiles, is_packed, paths_name};
use crate::paths::folder_key;
use crate::repo::{Error, Repo, read_err};
use crate::snapshot::Snapshots;
use lfs_usage::oplog_only_lfs_bytes;
use restore::{
    IndexLock, blob_in, changed, ensure_replaceable, move_refs, place_refs, put_back,
    restore_files, restore_stash_log, worktree_blobs,
};

/// Entries are kept for at least this long...
const KEEP_SECONDS: i64 = 30 * 24 * 60 * 60;
/// ...or at least this many, whichever keeps more (spec §3.3).
const KEEP_ENTRIES: usize = 2000;
/// Past this size the oldest entries go, whatever their age...
const KEEP_BYTES: u64 = 500 * 1024 * 1024;
/// ...but never the newest ones.
const KEEP_NEWEST: usize = 50;

/// Tiny cached summary of [`OpLog`]'s current undo/redo labels, invalidated by `log.json` length/mtime.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct HeadSummary {
    log_len: u64,
    log_mtime_ns: u128,
    undo: Option<String>,
    redo: Option<String>,
}

/// The per-repo undo log for actions that move refs or the index (spec §3.3):
/// before and after each action it keeps HEAD, the branch tip and a copy of the
/// `.git/index` file. No git process runs to record an entry.
pub struct OpLog {
    files: OpLogFiles,
    git_dir: PathBuf,
}

/// One recorded action, newest last.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub id: u64,
    /// Seconds since the Unix epoch.
    pub time: i64,
    /// What the user did, e.g. `Stage a.txt`.
    pub action: String,
    /// Undone entries can be redone until a new action is recorded.
    pub undone: bool,
    /// Work-tree paths a destructive action changed; undo restores exactly these.
    /// `log.json` leaves them out of packed entries: see [`OpLog::paths_of`].
    #[serde(default)]
    pub paths: Vec<String>,
    before: State,
    after: State,
}

/// What the op-log panel shows of an entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
pub struct OpEntry {
    pub id: u64,
    pub time: i64,
    pub action: String,
    pub undone: bool,
    /// Files a destructive action changed, which "Restore these files" puts back.
    pub paths: Vec<String>,
}

/// Disk footprint and prunable count of a repository's op log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct OpLogStats {
    pub entry_count: usize,
    pub total_bytes: u64,
    pub prunable_count: usize,
    pub reclaimable_bytes: u64,
}

/// An operation recorded in git's reflog outside gitgud.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ReflogEntry {
    pub id: String,
    pub short_id: String,
    pub selector: String,
    pub action: String,
    pub time: i64,
}

impl From<&Entry> for OpEntry {
    fn from(e: &Entry) -> Self {
        Self {
            id: e.id,
            time: e.time,
            action: e.action.clone(),
            undone: e.undone,
            paths: e.paths.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
enum MergeContent {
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

    fn trimmed_marker(&self) -> Self {
        match self {
            Self::Text(text) => Self::Text(text.trim().to_owned()),
            Self::Bytes { base64 } => Self::Bytes {
                base64: base64.clone(),
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct State {
    head: HeadState,
    /// File in the op-log folder holding the index; `None` when there was none.
    index: Option<String>,
    /// Snapshot tree of the work tree, for destructive actions only.
    #[serde(default)]
    worktree: Option<String>,
    /// git's files for a merge/rebase/sequencer op in progress (`MERGE_HEAD`...),
    /// so undo can put an operation back into, or out of, progress.
    #[serde(default)]
    merge: Vec<(String, MergeContent)>,
    /// During a rebase HEAD is detached: the branch being rebased (full ref) and its tip.
    #[serde(default)]
    rebasing: Option<(String, Option<String>)>,
    /// Every local branch (full ref) and its tip, sorted, so actions that move
    /// other branches (`rebase --update-refs`, rename, create) undo them too.
    #[serde(default)]
    branches: Vec<(String, String)>,
    /// `refs/stash` tip OID, saved when present.
    #[serde(default)]
    stash_ref: Option<String>,
    /// Contents of `.git/logs/refs/stash` so stash stack entries survive undo/redo.
    #[serde(default)]
    stash_log: Option<String>,
}

impl Entry {
    /// Whether its index copies are compressed and its paths in a file of their own.
    /// An older gitgud can't read such a copy, so it refuses to undo the entry
    /// before anything moves.
    fn is_packed(&self) -> bool {
        [&self.before.index, &self.after.index]
            .into_iter()
            .all(|name| name.as_deref().is_some_and(is_packed))
    }

    /// The names of its files in the op-log folder.
    fn files(&self) -> impl Iterator<Item = String> {
        let paths = self.before.worktree.is_some() && self.is_packed();
        self.before
            .index
            .iter()
            .chain(&self.after.index)
            .cloned()
            .chain(paths.then(|| paths_name(self.id, self.time)))
    }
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

fn tip_in<'a>(state: &'a State, name: &str) -> Option<&'a str> {
    state
        .branches
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, t)| t.as_str())
}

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
#[serde(tag = "kind", rename_all = "camelCase")]
enum HeadState {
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
    pub fn for_repo(repo: &Repo) -> Self {
        let git_dir = repo.gix().git_dir().to_owned();
        Self {
            files: OpLogFiles::new(git_dir.join("gitgud").join("oplog")),
            git_dir,
        }
    }

    /// Runs `op` and records it as `action`, if it succeeds.
    ///
    /// # Errors
    /// `op`'s error (nothing is recorded), or [`Error::Read`] when the op-log
    /// folder can't be written.
    pub fn record<T>(
        &self,
        repo: &Repo,
        git: &GitCli,
        action: &str,
        op: impl FnOnce() -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.record_inner(repo, git, action, None, op)
    }

    /// As [`OpLog::record`], for an action that can lose work-tree content in
    /// `paths` (discard, ...): the work tree is snapshotted before and after, so
    /// undo can put those files back.
    ///
    /// # Errors
    /// As [`OpLog::record`], or a snapshot's git error (then `op` doesn't run).
    pub fn record_destructive<T>(
        &self,
        repo: &Repo,
        git: &GitCli,
        action: &str,
        paths: &[String],
        op: impl FnOnce() -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.record_inner(repo, git, action, Some(paths), op)
    }

    fn record_inner<T>(
        &self,
        repo: &Repo,
        git: &GitCli,
        action: &str,
        destructive: Option<&[String]>,
        op: impl FnOnce() -> Result<T, Error>,
    ) -> Result<T, Error> {
        crate::jobs::name_write(action);
        // Undone entries are dropped by a new action, but only once the log that
        // forgets them is saved: an action that fails leaves redo as it was.
        let (undone, mut entries): (Vec<Entry>, Vec<Entry>) =
            self.load_packed()?.into_iter().partition(|e| e.undone);
        let id = entries
            .iter()
            .chain(&undone)
            .map(|e| e.id)
            .max()
            .map_or(1, |n| n + 1);
        let snapshot = destructive.map(|paths| (git, paths));
        let before = self.capture(repo, snapshot)?;
        let (value, label) = match op() {
            Ok(v) => (Ok(v), action.to_owned()),
            Err(e) => (Err(e), format!("{action} (failed)")),
        };
        let after = match self.capture(repo, snapshot) {
            Ok(after) => after,
            Err(capture) => {
                self.remove_unnamed(before.index, entries.iter().chain(&undone));
                return value.and(Err(capture));
            }
        };
        let hash_kind = repo.gix().object_hash();
        // A failed action that changed nothing isn't worth an entry; one that
        // stopped halfway is, so Ctrl+Z can take back what it did.
        if value.is_err() && self.same_state(&before, &after, hash_kind)? {
            let copies = before.index.into_iter().chain(after.index);
            self.remove_unnamed(copies, entries.iter().chain(&undone));
            return value;
        }
        let mut before = before;
        let mut after = after;
        prune_unchanged_branches(&mut before.branches, &mut after.branches);
        if before.stash_ref == after.stash_ref && before.stash_log == after.stash_log {
            for s in [&mut before, &mut after] {
                (s.stash_ref, s.stash_log) = (None, None);
            }
        }
        let mut entry = Entry {
            id,
            time: now_secs(),
            action: label,
            undone: false,
            paths: destructive.map(<[String]>::to_vec).unwrap_or_default(),
            before,
            after,
        };
        let saved = self.split_paths(&mut entry).and_then(|()| {
            entries.push(entry);
            let pruned = self.prune_collect(&mut entries);
            self.save(&entries).map(|()| pruned)
        });
        let pruned = match saved {
            Ok(pruned) => pruned,
            Err(err) => {
                if let Some(last) = entries.pop_if(|e| e.id == id) {
                    self.remove_unnamed(last.files(), entries.iter().chain(&undone));
                }
                return Err(err);
            }
        };
        let gone: Vec<Entry> = pruned.into_iter().chain(undone).collect();
        self.remove_unnamed(gone.iter().flat_map(Entry::files), &entries);
        if !kept_snapshot_trees(&gone).is_empty() {
            Snapshots::sync_kept(repo, git, &all_kept_snapshot_trees(repo, &entries)?)?;
        }
        value
    }

    /// Whether nothing the op log tracks differs between `a` and `b`.
    fn same_state(&self, a: &State, b: &State, hash_kind: gix::hash::Kind) -> Result<bool, Error> {
        let index = |s: &State| match &s.index {
            Some(name) => index_entries(&self.files.read_index(name)?, hash_kind),
            None => Ok(Vec::new()),
        };
        Ok(a.head == b.head
            && a.branches == b.branches
            && a.stash_ref == b.stash_ref
            && a.stash_log == b.stash_log
            && a.merge == b.merge
            && a.rebasing == b.rebasing
            && a.worktree == b.worktree
            && (a.index == b.index || index(a)? == index(b)?))
    }

    /// Every entry, oldest first.
    ///
    /// # Errors
    /// [`Error::Read`] when the log can't be read.
    pub fn entries(&self) -> Result<Vec<Entry>, Error> {
        let mut entries = self.load()?;
        entries.par_iter_mut().for_each(|e| match self.paths_of(e) {
            Ok(paths) => e.paths = paths,
            // One lost list mustn't hide the rest of the log; restoring that entry says so.
            Err(err) => eprintln!("gitgud: {err}"),
        });
        Ok(entries)
    }

    /// The entry `id`, with its paths, or `None` when it is gone.
    ///
    /// # Errors
    /// [`Error::Read`] when the log or the entry's paths can't be read.
    pub fn entry(&self, id: u64) -> Result<Option<Entry>, Error> {
        let Some(mut entry) = self.load()?.into_iter().find(|e| e.id == id) else {
            return Ok(None);
        };
        entry.paths = self.paths_of(&entry)?;
        Ok(Some(entry))
    }

    /// Puts back the files a destructive entry changed, as they were just before
    /// it, without undoing anything recorded after it.
    ///
    /// # Errors
    /// [`Error::Refused`] when the entry is unknown or changed no files.
    pub fn restore_entry_files(
        &self,
        repo: &Repo,
        git: &GitCli,
        entry_id: u64,
    ) -> Result<(), Error> {
        let entry = self
            .entry(entry_id)?
            .ok_or_else(|| Error::Refused(format!("op-log entry {entry_id} is gone")))?;
        match (&entry.before.worktree, entry.paths.is_empty()) {
            (Some(tree), false) => restore_files(repo, git, tree, &entry.paths),
            _ => Err(Error::Refused(format!(
                "\"{}\" changed no files to restore",
                entry.action
            ))),
        }
    }

    /// Puts the refs and index back to before the newest action that isn't undone.
    /// Returns that action's label.
    ///
    /// # Errors
    /// [`Error::Refused`] when there's nothing to undo, the repo changed outside
    /// gitgud since (then undoing could lose that change), or another git holds
    /// the index lock; [`Error::Command`] when git can't move a ref.
    pub fn undo(&self, repo: &Repo, git: &GitCli) -> Result<String, Error> {
        self.step(repo, git, true)
    }

    /// Returns the newest undo label and oldest redo label without loading `log.json` on cache hits.
    ///
    /// # Errors
    /// [`Error::Read`] when metadata or log files fail to read.
    pub fn undo_redo_labels(&self) -> Result<(Option<String>, Option<String>), Error> {
        let log_path = self.files.path("log.json");
        let Some((log_len, log_mtime_ns)) = log_stamp(&log_path)? else {
            return Ok((None, None));
        };
        let head_path = self.files.path("head.json");
        if let Ok(bytes) = fs::read(&head_path)
            && let Ok(head) = serde_json::from_slice::<HeadSummary>(&bytes)
            && head.log_len == log_len
            && head.log_mtime_ns == log_mtime_ns
        {
            return Ok((head.undo, head.redo));
        }
        let entries = self.load()?;
        let (undo, redo) = labels_for(&entries);
        let summary = HeadSummary {
            log_len,
            log_mtime_ns,
            undo: undo.clone(),
            redo: redo.clone(),
        };
        if let Ok(json) = serde_json::to_vec(&summary) {
            let _ = crate::atomic_file::write_atomic(&head_path, &json, false);
        }
        Ok((undo, redo))
    }

    /// Re-applies the oldest undone action. Returns its label.
    ///
    /// # Errors
    /// As [`OpLog::undo`].
    pub fn redo(&self, repo: &Repo, git: &GitCli) -> Result<String, Error> {
        self.step(repo, git, false)
    }

    /// Undoes `entry_id` and every newer active entry in order, saving `log.json` once.
    ///
    /// # Errors
    /// [`Error::Refused`] if `entry_id` is missing, already undone, or a step refuses.
    pub fn undo_to(&self, repo: &Repo, git: &GitCli, entry_id: u64) -> Result<String, Error> {
        let mut entries = self.load_packed()?;
        let target_idx = entries
            .iter()
            .position(|e| e.id == entry_id)
            .ok_or_else(|| Error::Refused(format!("op-log entry {entry_id} is gone")))?;
        if entries[target_idx].undone {
            return Err(Error::Refused(format!(
                "\"{}\" is already undone",
                entries[target_idx].action
            )));
        }
        let target_action = entries[target_idx].action.clone();
        let mut undone_any = false;
        while let Some(pos) = entries.iter().rposition(|e| !e.undone) {
            if pos < target_idx {
                break;
            }
            if let Err(err) = self.step_entry(repo, git, &mut entries, pos, true) {
                if (undone_any || entries[pos].undone)
                    && let Err(e) = self.save(&entries)
                {
                    eprintln!("gitgud: what was undone isn't in the op log: {e}");
                }
                return Err(err);
            }
            undone_any = true;
        }
        if undone_any {
            self.save(&entries)?;
        }
        Ok(target_action)
    }

    /// Undoes (`undo`) or redoes one entry. Everything that can refuse runs before
    /// anything moves: the index lock is taken first and held until the index is
    /// written, and the refs move in one transaction, so a refusal changes nothing.
    fn step(&self, repo: &Repo, git: &GitCli, undo: bool) -> Result<String, Error> {
        let mut entries = self.load_packed()?;
        let found = if undo {
            entries.iter().rposition(|e| !e.undone)
        } else {
            entries.iter().position(|e| e.undone)
        };
        let verb = if undo { "undo" } else { "redo" };
        let pos = found.ok_or_else(|| Error::Refused(format!("nothing to {verb}")))?;
        let stepped = self.step_entry(repo, git, &mut entries, pos, undo);
        if entries[pos].undone == undo {
            self.save(&entries)?;
        }
        stepped
    }

    fn step_entry(
        &self,
        repo: &Repo,
        git: &GitCli,
        entries: &mut [Entry],
        pos: usize,
        undo: bool,
    ) -> Result<String, Error> {
        let (verb, done) = if undo {
            ("undo", "undone")
        } else {
            ("redo", "redone")
        };
        let entry = &entries[pos];
        let (from, to) = if undo {
            (&entry.after, &entry.before)
        } else {
            (&entry.before, &entry.after)
        };
        let moved = moved_branches(entry);
        let stash_moved = stash_changed(entry);
        let all_paths = self.paths_of(entry)?;
        let lock = IndexLock::take(&self.git_dir)?;
        self.ensure_at(
            repo,
            git,
            (&entry.action, &all_paths),
            from,
            &moved,
            stash_moved,
            verb,
        )?;
        let index = to
            .index
            .as_ref()
            .map(|name| self.files.read_index(name))
            .transpose()?;
        let files = match (&from.worktree, &to.worktree) {
            (Some(now), Some(target)) => {
                Some((now, target, changed(repo, &all_paths, now, target)?))
            }
            _ => None,
        };
        if let Some((.., paths)) = &files {
            ensure_replaceable(repo, paths, verb, &entry.action)?;
        }
        let index_now = read_bytes(&self.git_dir.join("index"))?;
        let message = format!("gitgud: {verb} {}", entry.action);
        let roll_back = || {
            let refs = place_refs(repo, git, from, &moved, stash_moved, &message);
            let stash = if stash_moved {
                restore_stash_log(repo, from)
            } else {
                Ok(())
            };
            for failed in [refs, stash, self.restore_merge_files(from)] {
                if let Err(e) = failed {
                    eprintln!("gitgud: a failed {verb} wasn't put back whole: {e}");
                }
            }
        };
        move_refs(repo, git, from, to, &moved, stash_moved, &message)?;
        let restore_state = || -> Result<(), Error> {
            if stash_moved {
                restore_stash_log(repo, to)?;
            }
            self.restore_merge_files(to)
        };
        restore_state()
            .and_then(|()| lock.commit(index.as_deref()))
            .inspect_err(|_| roll_back())?;

        let action = entry.action.clone();
        if let Some((now, target, paths)) = files
            && let Err(e) = restore_files(repo, git, target, &paths)
        {
            let back = put_back(repo, git, now, &paths)
                .and_then(|()| IndexLock::take(&self.git_dir)?.commit(index_now.as_deref()));
            if back.is_ok() {
                roll_back();
                return Err(Error::Refused(format!(
                    "can't {verb} \"{action}\": its files couldn't be put back: {e}"
                )));
            }
            entries[pos].undone = undo;
            return Err(Error::Refused(format!(
                "\"{action}\" was {done}, but its files couldn't be put back: {e}"
            )));
        }
        entries[pos].undone = undo;
        Ok(action)
    }

    fn capture(&self, repo: &Repo, snapshot: Option<(&GitCli, &[String])>) -> Result<State, Error> {
        let index = self.git_dir.join("index");
        let copy = if index.exists() {
            Some(self.files.store_index(&index)?)
        } else {
            None
        };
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
            stash_ref: branch_tip(repo, "refs/stash")?,
            stash_log: read_optional(&repo.gix().common_dir().join("logs/refs/stash"))?,
        })
    }

    fn merge_files(&self) -> Result<Vec<(String, MergeContent)>, Error> {
        let mut found = Vec::new();
        for name in MERGE_FILES {
            match fs::read(self.git_dir.join(name)) {
                Ok(bytes) => found.push((name.to_owned(), MergeContent::from_bytes(bytes))),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(read_err(e)),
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

    fn restore_merge_files(&self, to: &State) -> Result<(), Error> {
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
            match fs::remove_dir_all(&tmp_dir) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(read_err(e)),
                _ => {}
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
                match fs::remove_dir_all(&dir) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(read_err(e)),
                    _ => {}
                }
                fs::rename(&tmp_dir, &dir).map_err(read_err)?;
                Ok(())
            };
            if let Err(err) = write_staged() {
                let _ = fs::remove_dir_all(&tmp_dir);
                return Err(err);
            }
        }
        Ok(())
    }

    /// Refuses when HEAD, the staged content, or (for destructive actions) the
    /// touched files differ from `expected`, one side of `entry`: something
    /// happened outside gitgud that the op log didn't see, and undoing over it
    /// would lose it.
    #[allow(clippy::too_many_arguments)]
    fn ensure_at(
        &self,
        repo: &Repo,
        git: &GitCli,
        (action, paths): (&str, &[String]),
        expected: &State,
        moved: &[String],
        stash_moved: bool,
        verb: &str,
    ) -> Result<(), Error> {
        let refused = || {
            Error::Refused(format!(
                "can't {verb} \"{action}\": the repository changed outside gitgud since"
            ))
        };
        let hash_kind = repo.gix().object_hash();
        let here = head_state(repo)?;
        let index_now = read_bytes(&self.git_dir.join("index"))?.unwrap_or_default();
        let index_then = match &expected.index {
            Some(name) => self.files.read_index(name)?,
            None => Vec::new(),
        };
        let same_index = index_now == index_then
            || index_entries(&index_now, hash_kind)? == index_entries(&index_then, hash_kind)?;
        let files = self.merge_files()?;
        let marker = |files: &[(String, MergeContent)]| -> Vec<(String, MergeContent)> {
            files
                .iter()
                .filter(|(n, _)| {
                    matches!(
                        n.as_str(),
                        "MERGE_HEAD"
                            | "CHERRY_PICK_HEAD"
                            | "REVERT_HEAD"
                            | "rebase-merge/msgnum"
                            | "rebase-merge/orig-head"
                            | "rebase-apply/next"
                            | "rebase-apply/orig-head"
                            | "sequencer/head"
                    )
                })
                .map(|(n, c)| (n.clone(), c.trimmed_marker()))
                .collect()
        };
        let same_merge = marker(&files) == marker(&expected.merge);
        let same_rebasing = match &expected.rebasing {
            Some((name, tip)) => branch_tip(repo, name)? == *tip,
            None => true,
        };
        let mut same_branches = true;
        for name in moved {
            same_branches &= branch_tip(repo, name)?.as_deref() == tip_in(expected, name);
        }
        let same_stash = if stash_moved {
            branch_tip(repo, "refs/stash")? == expected.stash_ref
                && read_optional(&repo.gix().common_dir().join("logs/refs/stash"))?
                    == expected.stash_log
        } else {
            true
        };
        if here != expected.head
            || !same_index
            || !same_merge
            || !same_rebasing
            || !same_branches
            || !same_stash
        {
            return Err(refused());
        }
        if let (Some(tree), false) = (&expected.worktree, paths.is_empty()) {
            let now = worktree_blobs(repo, git, paths)?;
            for (path, now) in paths.iter().zip(now) {
                if now != blob_in(repo, tree, path)? {
                    return Err(refused());
                }
            }
        }
        Ok(())
    }

    /// Lists recent entries in `.git/gitgud/oplog` and computes storage + prune preview.
    ///
    /// # Errors
    /// [`Error::Read`] when reading log files fails.
    pub fn stats(&self, repo: &Repo) -> Result<OpLogStats, Error> {
        self.stats_with_limits(repo, KEEP_ENTRIES, KEEP_SECONDS)
    }

    /// Computes op-log storage and prune preview under custom retention limits.
    ///
    /// # Errors
    /// [`Error::Read`] when reading log files fails.
    pub fn stats_with_limits(
        &self,
        repo: &Repo,
        keep_min: usize,
        max_age_secs: i64,
    ) -> Result<OpLogStats, Error> {
        let entries = self.load()?;
        Ok(self.compute_stats(repo, &entries, keep_min, max_age_secs))
    }

    /// Prunes entries exceeding both `keep_min` and `max_age_secs` (defaults: 2000, 30 days)
    /// and the oldest ones past the op log's size limit,
    /// unlinks dropped snapshot trees from [`crate::snapshot::SNAPSHOT_REF`], runs auto-gc,
    /// and returns updated storage stats.
    ///
    /// # Errors
    /// [`Error::Read`] or [`Error::Command`] on disk/git error.
    pub fn prune_now(
        &self,
        repo: &Repo,
        git: &GitCli,
        keep_min: usize,
        max_age_secs: i64,
    ) -> Result<OpLogStats, Error> {
        let mut entries = self.load_packed()?;
        let end = prune_end(
            &entries,
            &self.files.sizes(),
            keep_min,
            now_secs() - max_age_secs,
            KEEP_BYTES,
        );
        let changed = end > 0;
        if changed {
            let pruned: Vec<Entry> = entries.drain(..end).collect();
            self.save(&entries)?;
            self.remove_unnamed(pruned.iter().flat_map(Entry::files), &entries);
        }
        let synced = Snapshots::sync_kept(repo, git, &all_kept_snapshot_trees(repo, &entries)?)?;
        if changed || synced {
            let _ = git.run(repo.root(), &["gc", "--auto"], None);
        }
        Ok(self.compute_stats(repo, &entries, keep_min, max_age_secs))
    }

    fn compute_stats(
        &self,
        repo: &Repo,
        entries: &[Entry],
        keep_min: usize,
        max_age_secs: i64,
    ) -> OpLogStats {
        let sizes = self.files.sizes();
        let total_bytes: u64 = sizes.values().sum();
        let oldest = now_secs() - max_age_secs;
        let prune_end = prune_end(entries, &sizes, keep_min, oldest, KEEP_BYTES);
        let kept: HashSet<String> = entries[prune_end..].iter().flat_map(Entry::files).collect();
        let reclaimable_bytes: u64 = entries[..prune_end]
            .iter()
            .flat_map(Entry::files)
            .collect::<HashSet<_>>()
            .difference(&kept)
            .filter_map(|name| sizes.get(name))
            .sum();
        let (lfs_total, lfs_reclaimable) = oplog_only_lfs_bytes(repo, entries, prune_end);
        OpLogStats {
            entry_count: entries.len(),
            total_bytes: total_bytes + lfs_total,
            prunable_count: prune_end,
            reclaimable_bytes: reclaimable_bytes + lfs_reclaimable,
        }
    }

    /// Takes the entries past the op log's limits out of `entries`.
    fn prune_collect(&self, entries: &mut Vec<Entry>) -> Vec<Entry> {
        let end = outgrown(entries, &self.files.sizes(), now_secs() - KEEP_SECONDS);
        entries.drain(..end).collect()
    }

    /// Deletes those of `names` that no entry in `kept` names.
    fn remove_unnamed<'a>(
        &self,
        names: impl IntoIterator<Item = String>,
        kept: impl IntoIterator<Item = &'a Entry>,
    ) {
        let kept: HashSet<String> = kept.into_iter().flat_map(Entry::files).collect();
        for name in names {
            if !kept.contains(&name) {
                self.files.remove(&name);
            }
        }
    }

    /// The work-tree paths `entry` changed.
    fn paths_of(&self, entry: &Entry) -> Result<Vec<String>, Error> {
        if entry.before.worktree.is_some() && entry.is_packed() {
            self.files.read_paths(&paths_name(entry.id, entry.time))
        } else {
            Ok(entry.paths.clone())
        }
    }

    /// Moves a packed entry's paths, most of the log's size, to their own file.
    fn split_paths(&self, entry: &mut Entry) -> Result<(), Error> {
        if entry.before.worktree.is_some() && entry.is_packed() {
            let paths = std::mem::take(&mut entry.paths);
            self.files
                .write_paths(&paths_name(entry.id, entry.time), &paths)?;
        }
        Ok(())
    }

    /// As [`OpLog::load`], first packing the entries an older gitgud wrote.
    fn load_packed(&self) -> Result<Vec<Entry>, Error> {
        let mut entries = self.load()?;
        let raw: Vec<String> = entries
            .iter()
            .flat_map(|e| e.before.index.iter().chain(&e.after.index))
            .filter(|name| !is_packed(name) && self.files.path(name).exists())
            .cloned()
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        if raw.is_empty() {
            return Ok(entries);
        }
        let packed: HashMap<&str, String> = raw
            .par_iter()
            .map(|name| Ok((name.as_str(), self.files.pack_index(name)?)))
            .collect::<Result<_, Error>>()?;
        for entry in &mut entries {
            let names = [&mut entry.before.index, &mut entry.after.index];
            let mut renamed = false;
            for name in names.into_iter().flatten() {
                if let Some(new) = packed.get(name.as_str()) {
                    name.clone_from(new);
                    renamed = true;
                }
            }
            if renamed {
                self.split_paths(entry)?;
            }
        }
        self.save(&entries)?;
        self.remove_unnamed(raw, &entries);
        Ok(entries)
    }

    fn load(&self) -> Result<Vec<Entry>, Error> {
        match fs::read(self.files.path("log.json")) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(read_err),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(read_err(e)),
        }
    }

    fn save(&self, entries: &[Entry]) -> Result<(), Error> {
        let log_path = self.files.path("log.json");
        let json = serde_json::to_vec(entries).map_err(read_err)?;
        crate::atomic_file::write_atomic(&log_path, &json, true).map_err(read_err)?;
        if let Ok(Some((log_len, log_mtime_ns))) = log_stamp(&log_path) {
            let (undo, redo) = labels_for(entries);
            let head = HeadSummary {
                log_len,
                log_mtime_ns,
                undo,
                redo,
            };
            if let Ok(head_json) = serde_json::to_vec(&head) {
                let _ = crate::atomic_file::write_atomic(
                    &self.files.path("head.json"),
                    &head_json,
                    false,
                );
            }
        }
        Ok(())
    }
}

/// An op-log label for an action on files: `Stage a.txt`, `Stage 3 files`.
pub fn label_paths(verb: &str, paths: &[String]) -> String {
    match paths {
        [one] => format!("{verb} {one}"),
        many => format!("{verb} {} files", many.len()),
    }
}

/// An op-log label for a commit: its subject, cut at 60 characters.
pub fn label_commit(message: &str) -> String {
    label_with_subject("Commit", message)
}

/// An op-log label for amending a commit: its subject, cut at 60 characters.
pub fn label_amend(message: &str) -> String {
    label_with_subject("Amend", message)
}

impl Repo {
    /// Recent git reflog moves made outside gitgud (terminal, IDE, coding agents).
    ///
    /// # Errors
    /// [`Error::Command`] when `git reflog` fails.
    pub fn outside_reflog(&self, git: &GitCli, limit: usize) -> Result<Vec<ReflogEntry>, Error> {
        let repo = self.gix();
        if repo.head().map_err(read_err)?.is_unborn() {
            return Ok(Vec::new());
        }
        let limit = limit.clamp(1, 200);
        let fetch_n = (limit.saturating_mul(4)).clamp(limit, 800).to_string();
        let out = git.run(
            self.root(),
            &[
                "reflog",
                "--date=unix",
                "--format=%H%x1f%h%x1f%gd%x1f%gs%x1f%ct",
                "-n",
                &fetch_n,
            ],
            None,
        )?;
        Ok(out
            .lines()
            .filter_map(|line| {
                let cols: Vec<&str> = line.split('\x1f').collect();
                if cols.len() < 5 {
                    return None;
                }
                if cols[3].starts_with("gitgud:") {
                    return None;
                }
                let action_time = cols[2]
                    .split_once("@{")
                    .and_then(|(_, rest)| rest.strip_suffix('}'))
                    .and_then(|ts| ts.trim().parse::<i64>().ok())
                    .unwrap_or_else(|| cols[4].trim().parse().unwrap_or(0));
                Some(ReflogEntry {
                    id: cols[0].to_owned(),
                    short_id: cols[1].to_owned(),
                    selector: cols[2].to_owned(),
                    action: cols[3].to_owned(),
                    time: action_time,
                })
            })
            .take(limit)
            .collect())
    }
}

/// `verb` and the message's quoted subject, cut at 60 characters.
fn label_with_subject(verb: &str, message: &str) -> String {
    let subject = message.lines().next().unwrap_or("").trim();
    let short: String = subject.chars().take(60).collect();
    let cut = if short.len() < subject.len() {
        "…"
    } else {
        ""
    };
    format!("{verb} \"{short}{cut}\"")
}

fn head_state(repo: &Repo) -> Result<HeadState, Error> {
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

fn branch_tip(repo: &Repo, name: &str) -> Result<Option<String>, Error> {
    let gix = repo.gix();
    Ok(gix
        .try_find_reference(name)
        .map_err(read_err)?
        .and_then(|r| r.target().try_id().map(|id| id.to_hex().to_string())))
}

fn branch_tips(repo: &Repo) -> Result<Vec<(String, String)>, Error> {
    Ok(local_branches(&repo.gix())?
        .into_iter()
        .map(|b| (b.full.as_bstr().to_string(), b.tip.to_hex().to_string()))
        .collect())
}

/// What an index stages, ignoring the stat data `git status` rewrites.
pub fn index_entries(
    bytes: &[u8],
    hash_kind: gix::hash::Kind,
) -> Result<Vec<(String, String, u32, u32)>, Error> {
    if bytes.is_empty() {
        return Ok(Vec::new());
    }
    let (file, _) = gix::index::State::from_bytes(
        bytes,
        filetime::FileTime::zero(),
        hash_kind,
        Default::default(),
    )
    .map_err(read_err)?;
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

pub(crate) fn snapshot_trees_in_log(log_path: &Path) -> Result<Vec<String>, Error> {
    let entries: Vec<Entry> = match fs::read(log_path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(read_err)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(read_err(e)),
    };
    Ok(kept_snapshot_trees(&entries))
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

fn kept_snapshot_trees(entries: &[Entry]) -> Vec<String> {
    let mut kept = Vec::new();
    for entry in entries {
        if let Some(tree) = &entry.before.worktree {
            kept.push(tree.clone());
        }
        if let Some(tree) = &entry.after.worktree {
            kept.push(tree.clone());
        }
    }
    kept
}

fn all_kept_snapshot_trees(repo: &Repo, entries: &[Entry]) -> Result<Vec<String>, Error> {
    let gix_repo = repo.gix();
    let current_git_dir = folder_key(gix_repo.git_dir());
    let mut all_kept = kept_snapshot_trees(entries);
    let common_dir = gix_repo.common_dir();
    if folder_key(common_dir) != current_git_dir {
        all_kept.extend(snapshot_trees_in_log(
            &common_dir.join("gitgud").join("oplog").join("log.json"),
        )?);
    }
    let worktrees_dir = common_dir.join("worktrees");
    if worktrees_dir.is_dir() {
        for entry in std::fs::read_dir(&worktrees_dir).map_err(read_err)? {
            let entry = entry.map_err(read_err)?;
            let dir = entry.path();
            if dir.is_dir() && folder_key(&dir) != current_git_dir {
                all_kept.extend(snapshot_trees_in_log(
                    &dir.join("gitgud").join("oplog").join("log.json"),
                )?);
            }
        }
    }
    Ok(all_kept)
}

fn labels_for(entries: &[Entry]) -> (Option<String>, Option<String>) {
    let done = entries.iter().rposition(|e| !e.undone);
    let undo = done.map(|i| entries[i].action.clone());
    let tail = done.map_or(entries, |i| &entries[i + 1..]);
    let redo = tail.iter().find(|e| e.undone).map(|e| e.action.clone());
    (undo, redo)
}

fn log_stamp(path: &Path) -> Result<Option<(u64, u128)>, Error> {
    match fs::metadata(path) {
        Ok(meta) => {
            let mtime = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_nanos());
            Ok(Some((meta.len(), mtime)))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(read_err(e)),
    }
}

fn prune_unchanged_branches(before: &mut Vec<(String, String)>, after: &mut Vec<(String, String)>) {
    let before_map: HashMap<&str, &str> = before
        .iter()
        .map(|(n, t)| (n.as_str(), t.as_str()))
        .collect();
    let after_map: HashMap<&str, &str> = after
        .iter()
        .map(|(n, t)| (n.as_str(), t.as_str()))
        .collect();
    let changed: HashSet<String> = before
        .iter()
        .chain(after.iter())
        .map(|(n, _)| n)
        .filter(|n| before_map.get(n.as_str()) != after_map.get(n.as_str()))
        .cloned()
        .collect();
    before.retain(|(n, _)| changed.contains(n));
    after.retain(|(n, _)| changed.contains(n));
}

/// How many of the oldest entries a new action pushes out. A log past its size
/// limit is cut to nine tenths of it, so the next actions have nothing to prune.
fn outgrown(entries: &[Entry], sizes: &HashMap<String, u64>, cutoff: i64) -> usize {
    let end = |budget| prune_end(entries, sizes, KEEP_ENTRIES, cutoff, budget);
    match end(KEEP_BYTES) {
        0 => 0,
        _ => end(KEEP_BYTES / 10 * 9),
    }
}

/// How many of the oldest entries go: those past both `keep_min` and `cutoff`, and
/// those whose files no longer fit in `budget` (but never the newest [`KEEP_NEWEST`]).
fn prune_end(
    entries: &[Entry],
    sizes: &HashMap<String, u64>,
    keep_min: usize,
    cutoff: i64,
    budget: u64,
) -> usize {
    let aged = entries
        .iter()
        .take(entries.len().saturating_sub(keep_min))
        .take_while(|e| e.time < cutoff)
        .count();
    let mut counted = HashSet::new();
    let mut total = 0;
    let fitting = entries
        .iter()
        .rev()
        .enumerate()
        .take_while(|(newer, entry)| {
            for name in entry.files() {
                let size = sizes.get(&name).copied().unwrap_or(0);
                if counted.insert(name) {
                    total += size;
                }
            }
            total <= budget || *newer < KEEP_NEWEST
        })
        .count();
    aged.max(entries.len() - fitting)
}

fn stash_changed(entry: &Entry) -> bool {
    entry.before.stash_ref != entry.after.stash_ref
        || entry.before.stash_log != entry.after.stash_log
}

fn read_optional(path: &Path) -> Result<Option<String>, Error> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(read_err(e)),
    }
}

fn read_bytes(path: &Path) -> Result<Option<Vec<u8>>, Error> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(read_err(e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_entries_a_newer_gitgud_wrote_with_fields_it_does_not_know() {
        let json = r#"{"id":7,"time":1,"action":"Stage a.txt","undone":false,"tag":"new",
            "before":{"head":{"kind":"detached","id":"a","extra":1},"index":null,"later":[]},
            "after":{"head":{"kind":"branch","name":"refs/heads/main","tip":null},"index":"7-after.index"}}"#;
        let e: Entry = serde_json::from_str(json).unwrap();
        assert_eq!((e.id, e.action.as_str()), (7, "Stage a.txt"));
        assert!(e.paths.is_empty());
        assert_eq!(e.after.index.as_deref(), Some("7-after.index"));
    }

    fn entry(id: u64, time: i64, dir: &Path) -> Entry {
        let name = format!("{id}-before.index");
        fs::write(dir.join(&name), b"x").unwrap();
        let state = |index| State {
            head: HeadState::Detached { id: "0".repeat(40) },
            index,
            worktree: None,
            merge: Vec::new(),
            rebasing: None,
            branches: Vec::new(),
            stash_ref: None,
            stash_log: None,
        };
        Entry {
            id,
            time,
            action: format!("action {id}"),
            undone: false,
            paths: Vec::new(),
            before: state(Some(name)),
            after: state(None),
        }
    }

    const MB: u64 = 1024 * 1024;

    #[test]
    fn prunes_only_entries_that_are_both_old_and_beyond_the_count() {
        let tmp = tempfile::tempdir().unwrap();
        let log = OpLog {
            files: OpLogFiles::new(tmp.path().to_owned()),
            git_dir: tmp.path().to_owned(),
        };
        let old = now_secs() - KEEP_SECONDS - 60;
        let mut entries: Vec<Entry> = (0..KEEP_ENTRIES as u64 + 5)
            .map(|i| entry(i, old, tmp.path()))
            .collect();

        let pruned = log.prune_collect(&mut entries);
        log.remove_unnamed(pruned.iter().flat_map(Entry::files), &entries);

        assert_eq!(entries.len(), KEEP_ENTRIES);
        assert_eq!(entries[0].id, 5);
        assert!(
            !tmp.path().join("0-before.index").exists(),
            "pruned index copies are deleted"
        );
        assert!(tmp.path().join("5-before.index").exists());
    }

    /// `count` recent entries, each with one index copy of `size` bytes.
    fn sized(count: u64, size: u64) -> (Vec<Entry>, HashMap<String, u64>) {
        let tmp = tempfile::tempdir().unwrap();
        let entries: Vec<Entry> = (0..count)
            .map(|i| entry(i, now_secs(), tmp.path()))
            .collect();
        let sizes = entries
            .iter()
            .flat_map(Entry::files)
            .map(|name| (name, size))
            .collect();
        (entries, sizes)
    }

    #[test]
    fn the_oldest_entries_go_once_the_log_outgrows_its_size_limit() {
        let (entries, sizes) = sized(140, 4 * MB);
        let end = prune_end(&entries, &sizes, KEEP_ENTRIES, 0, KEEP_BYTES);
        assert_eq!(entries.len() - end, 125);
    }

    #[test]
    fn a_full_log_is_cut_with_room_to_spare() {
        let (entries, sizes) = sized(126, 4 * MB);
        assert_eq!(entries.len() - outgrown(&entries, &sizes, 0), 112);
        let (entries, sizes) = sized(125, 4 * MB);
        assert_eq!(outgrown(&entries, &sizes, 0), 0);
    }

    #[test]
    fn the_newest_entries_stay_whatever_their_size() {
        let (entries, sizes) = sized(60, 100 * MB);
        let end = prune_end(&entries, &sizes, KEEP_ENTRIES, 0, KEEP_BYTES);
        assert_eq!(entries.len() - end, KEEP_NEWEST);
    }

    #[test]
    fn a_copy_shared_by_entries_counts_once() {
        let (mut entries, _) = sized(200, 0);
        for e in &mut entries {
            e.before.index = Some("shared.index".into());
        }
        let sizes = HashMap::from([("shared.index".to_owned(), 400 * MB)]);
        assert_eq!(prune_end(&entries, &sizes, KEEP_ENTRIES, 0, KEEP_BYTES), 0);
    }

    #[test]
    fn labels_name_the_files_or_count_them() {
        assert_eq!(label_paths("Stage", &["a.txt".into()]), "Stage a.txt");
        assert_eq!(
            label_paths("Unstage", &["a".into(), "b".into()]),
            "Unstage 2 files"
        );
    }

    #[test]
    fn commit_labels_use_the_subject_cut_short() {
        assert_eq!(label_commit("Fix it\n\nbody"), "Commit \"Fix it\"");
        let long = "x".repeat(80);
        assert_eq!(
            label_commit(&long),
            format!("Commit \"{}…\"", "x".repeat(60))
        );
        assert_eq!(label_commit("ünïcødé"), "Commit \"ünïcødé\"");
    }

    #[test]
    fn keeps_recent_entries_past_the_count() {
        let (entries, sizes) = sized(KEEP_ENTRIES as u64 + 5, 1);
        let cutoff = now_secs() - KEEP_SECONDS;
        assert_eq!(
            prune_end(&entries, &sizes, KEEP_ENTRIES, cutoff, KEEP_BYTES),
            0
        );
    }

    #[test]
    fn caches_head_labels_prunes_unchanged_branches_and_batches_undo_to() {
        let repo = crate::testing::TestRepo::init();
        repo.write("a.txt", "1").commit_all("init");
        repo.git(&["branch", "other"]);
        let git = GitCli::new(&crate::git::locate().unwrap());
        let opened = crate::repo::open(repo.path()).unwrap();
        let log = OpLog::for_repo(&opened);

        repo.write("a.txt", "2");
        log.record(&opened, &git, "Stage a.txt", || {
            opened.stage(&git, &["a.txt".into()])
        })
        .unwrap();
        repo.write("b.txt", "1");
        log.record(&opened, &git, "Stage b.txt", || {
            opened.stage(&git, &["b.txt".into()])
        })
        .unwrap();

        let entries = log.entries().unwrap();
        assert_eq!(entries.len(), 2);
        assert!(
            entries[0].before.branches.is_empty() && entries[0].after.branches.is_empty(),
            "unchanged branches omitted"
        );
        assert!(opened.git_dir().join("gitgud/oplog/head.json").is_file());
        assert_eq!(
            log.undo_redo_labels().unwrap(),
            (Some("Stage b.txt".into()), None)
        );

        let first_id = entries[0].id;
        let label = log.undo_to(&opened, &git, first_id).unwrap();
        assert_eq!(label, "Stage a.txt");
        assert_eq!(
            log.undo_redo_labels().unwrap(),
            (None, Some("Stage a.txt".into()))
        );
    }

    #[test]
    fn keeps_the_stash_only_in_entries_that_moved_it() {
        let repo = crate::testing::TestRepo::init();
        repo.write("a.txt", "1").commit_all("init");
        repo.write("a.txt", "2");
        repo.git(&["stash"]);
        let git = GitCli::new(&crate::git::locate().unwrap());
        let opened = crate::repo::open(repo.path()).unwrap();
        let log = OpLog::for_repo(&opened);

        repo.write("b.txt", "1");
        log.record(&opened, &git, "Stage b.txt", || {
            opened.stage(&git, &["b.txt".into()])
        })
        .unwrap();
        log.record(&opened, &git, "Drop stash", || {
            git.run(opened.root(), &["stash", "drop"], None).map(|_| ())
        })
        .unwrap();

        let entries = log.entries().unwrap();
        let stash = |s: &State| (s.stash_ref.is_some(), s.stash_log.is_some());
        assert_eq!(stash(&entries[0].before), (false, false), "unmoved");
        assert_eq!(stash(&entries[0].after), (false, false));
        assert_eq!(stash(&entries[1].before), (true, true), "dropped");
        assert_eq!(stash(&entries[1].after), (false, false));

        log.undo(&opened, &git).unwrap();
        assert_eq!(repo.git(&["stash", "list"]).lines().count(), 1);
    }
}
