use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use serde::{Deserialize, Serialize};

use crate::cli::GitCli;
use crate::repo::{Error, Repo, read_err};
use crate::snapshot::Snapshots;
use crate::worktree::{quote, remove_worktree_path, symlink_git_bytes};

/// Entries are kept for at least this long...
const KEEP_SECONDS: i64 = 30 * 24 * 60 * 60;
/// ...or at least this many, whichever keeps more (spec §3.3).
const KEEP_ENTRIES: usize = 2000;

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
    dir: PathBuf,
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
    #[serde(default)]
    pub paths: Vec<String>,
    before: State,
    after: State,
}

/// What the op-log panel shows of an entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OpEntry {
    pub id: u64,
    pub time: i64,
    pub action: String,
    pub undone: bool,
    /// Files a destructive action changed, which "Restore these files" puts back.
    pub paths: Vec<String>,
}

/// Disk footprint and prunable count of a repository's op log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpLogStats {
    pub entry_count: usize,
    pub total_bytes: u64,
    pub prunable_count: usize,
    pub reclaimable_bytes: u64,
}

/// An operation recorded in git's reflog outside gitgud.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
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
            dir: git_dir.join("gitgud").join("oplog"),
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
            self.load()?.into_iter().partition(|e| e.undone);
        let id = entries
            .iter()
            .chain(&undone)
            .map(|e| e.id)
            .max()
            .map_or(1, |n| n + 1);
        let snapshot = destructive.map(|paths| (git, paths));
        let before = self.capture(repo, snapshot, id, "before")?;
        let (value, label) = match op() {
            Ok(v) => (Ok(v), action.to_owned()),
            Err(e) => (Err(e), format!("{action} (failed)")),
        };
        let after = match self.capture(repo, snapshot, id, "after") {
            Ok(after) => after,
            Err(capture) => {
                let kept = referenced_index_files(entries.iter().chain(&undone));
                self.remove_files_unreferenced(&before, &kept);
                return value.and(Err(capture));
            }
        };
        let hash_kind = repo.gix().object_hash();
        // A failed action that changed nothing isn't worth an entry; one that
        // stopped halfway is, so Ctrl+Z can take back what it did.
        if value.is_err() && self.same_state(&before, &after, hash_kind)? {
            let kept = referenced_index_files(entries.iter().chain(&undone));
            self.remove_files_unreferenced(&before, &kept);
            self.remove_files_unreferenced(&after, &kept);
            return value;
        }
        let mut before = before;
        let mut after = after;
        prune_unchanged_branches(&mut before.branches, &mut after.branches);
        entries.push(Entry {
            id,
            time: now(),
            action: label,
            undone: false,
            paths: destructive.map(<[String]>::to_vec).unwrap_or_default(),
            before,
            after,
        });
        let (pruned, pruned_snapshot) = self.prune_collect(&mut entries);
        if let Err(err) = self.save(&entries) {
            if let Some(last) = entries.pop() {
                let kept = referenced_index_files(entries.iter().chain(&undone));
                self.remove_files_unreferenced(&last.before, &kept);
                self.remove_files_unreferenced(&last.after, &kept);
            }
            return Err(err);
        }
        let mut dropped_snapshot = false;
        let kept = referenced_index_files(entries.iter());
        for e in pruned.iter().chain(&undone) {
            self.remove_files_unreferenced(&e.before, &kept);
            self.remove_files_unreferenced(&e.after, &kept);
            dropped_snapshot |= e.before.worktree.is_some() || e.after.worktree.is_some();
        }
        if dropped_snapshot || pruned_snapshot {
            Snapshots::sync_kept(repo, git, &kept_snapshot_trees(&entries))?;
        }
        value
    }

    /// Whether nothing the op log tracks differs between `a` and `b`.
    fn same_state(&self, a: &State, b: &State, hash_kind: gix::hash::Kind) -> Result<bool, Error> {
        let index = |s: &State| match &s.index {
            Some(name) => index_entries(&self.dir.join(name), hash_kind),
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
        self.load()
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
        let entries = self.load()?;
        let entry = entries
            .iter()
            .find(|e| e.id == entry_id)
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
        let log_path = self.dir.join("log.json");
        let Some((log_len, log_mtime_ns)) = log_stamp(&log_path)? else {
            return Ok((None, None));
        };
        let head_path = self.dir.join("head.json");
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
        let mut entries = self.load()?;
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
                if undone_any {
                    let _ = self.save(&entries);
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
        let mut entries = self.load()?;
        let found = if undo {
            entries.iter().rposition(|e| !e.undone)
        } else {
            entries.iter().position(|e| e.undone)
        };
        let verb = if undo { "undo" } else { "redo" };
        let pos = found.ok_or_else(|| Error::Refused(format!("nothing to {verb}")))?;
        let action = self.step_entry(repo, git, &mut entries, pos, undo)?;
        self.save(&entries)?;
        Ok(action)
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
        let lock = IndexLock::take(&self.git_dir)?;
        self.ensure_at(repo, git, entry, from, &moved, stash_moved, verb)?;
        let index = to
            .index
            .as_ref()
            .map(|name| fs::read(self.dir.join(name)).map_err(read_err))
            .transpose()?;
        let message = format!("gitgud: {verb} {}", entry.action);
        move_refs(repo, git, from, to, &moved, stash_moved, &message)?;
        let restore_state = || -> Result<(), Error> {
            if stash_moved {
                restore_stash_log(repo, to)?;
            }
            self.restore_merge_files(to)?;
            Ok(())
        };
        if let Err(err) = restore_state() {
            let _ = move_refs_best_effort(repo, git, from, &moved, stash_moved, &message);
            if stash_moved {
                let _ = restore_stash_log(repo, from);
            }
            let _ = self.restore_merge_files(from);
            return Err(err);
        }
        if let Err(err) = lock.commit(index.as_deref()) {
            let _ = move_refs_best_effort(repo, git, from, &moved, stash_moved, &message);
            if stash_moved {
                let _ = restore_stash_log(repo, from);
            }
            let _ = self.restore_merge_files(from);
            return Err(err);
        }

        let action = entry.action.clone();
        let paths = entry.paths.clone();
        let tree = to.worktree.clone();
        entries[pos].undone = undo;
        if let (Some(tree), false) = (tree, paths.is_empty()) {
            restore_files(repo, git, &tree, &paths).map_err(|e| {
                Error::Refused(format!(
                    "\"{action}\" was {done}, but its files couldn't be put back: {e}"
                ))
            })?;
        }
        Ok(action)
    }

    fn capture(
        &self,
        repo: &Repo,
        snapshot: Option<(&GitCli, &[String])>,
        id: u64,
        when: &str,
    ) -> Result<State, Error> {
        fs::create_dir_all(&self.dir).map_err(read_err)?;
        let index = self.git_dir.join("index");
        let copy = if index.exists() {
            Some(self.store_index(&index, id, when)?)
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
        entry: &Entry,
        expected: &State,
        moved: &[String],
        stash_moved: bool,
        verb: &str,
    ) -> Result<(), Error> {
        let (paths, action) = (&entry.paths, &entry.action);
        let refused = || {
            Error::Refused(format!(
                "can't {verb} \"{action}\": the repository changed outside gitgud since"
            ))
        };
        let hash_kind = repo.gix().object_hash();
        let here = head_state(repo)?;
        let same_index = index_entries(&self.git_dir.join("index"), hash_kind)?
            == match &expected.index {
                Some(name) => {
                    let copy = self.dir.join(name);
                    if !copy.exists() {
                        return Err(Error::Read(format!(
                            "the op log's copy of the index ({name}) is missing"
                        )));
                    }
                    index_entries(&copy, hash_kind)?
                }
                None => Vec::new(),
            };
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

    /// Prunes entries exceeding both `keep_min` and `max_age_secs` (defaults: 2000, 30 days),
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
        let mut entries = self.load()?;
        let cutoff = now() - max_age_secs;
        let mut pruned = Vec::new();
        while entries.len() > keep_min && entries[0].time < cutoff {
            pruned.push(entries.remove(0));
        }
        let changed = !pruned.is_empty();
        if changed {
            fs::create_dir_all(&self.dir).map_err(read_err)?;
            self.save(&entries)?;
            let kept = referenced_index_files(entries.iter());
            for old in &pruned {
                self.remove_files_unreferenced(&old.before, &kept);
                self.remove_files_unreferenced(&old.after, &kept);
            }
        }
        let synced = Snapshots::sync_kept(repo, git, &kept_snapshot_trees(&entries))?;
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
        let mut total_bytes = 0u64;
        if let Ok(read) = fs::read_dir(&self.dir) {
            for e in read.flatten() {
                if let Ok(m) = e.metadata()
                    && m.is_file()
                {
                    total_bytes += m.len();
                }
            }
        }
        let cutoff = now() - max_age_secs;
        let mut prune_end = 0usize;
        for (idx, e) in entries.iter().enumerate() {
            if entries.len() - idx > keep_min && e.time < cutoff {
                prune_end = idx + 1;
            } else {
                break;
            }
        }
        let kept = referenced_index_files(entries[prune_end..].iter());
        let mut counted_reclaim = HashSet::new();
        let mut reclaimable_bytes = 0u64;
        for e in &entries[..prune_end] {
            for name in e.before.index.iter().chain(&e.after.index) {
                let key = name.as_str();
                if !kept.contains(key) && counted_reclaim.insert(key) {
                    reclaimable_bytes += fs::metadata(self.dir.join(name)).map_or(0, |m| m.len());
                }
            }
        }
        let (lfs_total, lfs_reclaimable) = oplog_only_lfs_bytes(repo, entries, prune_end);
        OpLogStats {
            entry_count: entries.len(),
            total_bytes: total_bytes + lfs_total,
            prunable_count: prune_end,
            reclaimable_bytes: reclaimable_bytes + lfs_reclaimable,
        }
    }

    fn prune_collect(&self, entries: &mut Vec<Entry>) -> (Vec<Entry>, bool) {
        let cutoff = now() - KEEP_SECONDS;
        let mut pruned = Vec::new();
        let mut dropped_snapshot = false;
        while entries.len() > KEEP_ENTRIES && entries[0].time < cutoff {
            let old = entries.remove(0);
            dropped_snapshot |= old.before.worktree.is_some() || old.after.worktree.is_some();
            pruned.push(old);
        }
        (pruned, dropped_snapshot)
    }

    #[cfg(test)]
    fn prune(&self, entries: &mut Vec<Entry>) -> bool {
        let (pruned, dropped_snapshot) = self.prune_collect(entries);
        let kept = referenced_index_files(entries.iter());
        for old in &pruned {
            self.remove_files_unreferenced(&old.before, &kept);
            self.remove_files_unreferenced(&old.after, &kept);
        }
        dropped_snapshot
    }

    fn remove_files_unreferenced(&self, state: &State, kept: &HashSet<&str>) {
        if let Some(name) = &state.index
            && !kept.contains(name.as_str())
        {
            let _ = fs::remove_file(self.dir.join(name));
        }
    }

    fn store_index(&self, index_path: &Path, id: u64, when: &str) -> Result<String, Error> {
        let bytes = fs::read(index_path).map_err(read_err)?;
        let hash = xxhash_rust::xxh64::xxh64(&bytes, 0);
        let dedup_name = format!("idx-{hash:016x}-{}.index", bytes.len());
        let dedup_path = self.dir.join(&dedup_name);
        if let Ok(existing) = fs::read(&dedup_path) {
            if existing == bytes {
                return Ok(dedup_name);
            }
            let fallback = format!("{id}-{when}.index");
            crate::atomic_file::write_atomic(&self.dir.join(&fallback), &bytes, false)
                .map_err(read_err)?;
            return Ok(fallback);
        }
        crate::atomic_file::write_atomic(&dedup_path, &bytes, false).map_err(read_err)?;
        Ok(dedup_name)
    }

    fn load(&self) -> Result<Vec<Entry>, Error> {
        match fs::read(self.dir.join("log.json")) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(read_err),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(read_err(e)),
        }
    }

    fn save(&self, entries: &[Entry]) -> Result<(), Error> {
        let log_path = self.dir.join("log.json");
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
                    &self.dir.join("head.json"),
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

/// The blob id each of `paths` would get in a snapshot (through git's clean
/// filters, as `add` does), `None` where the file is gone: one `hash-object`
/// for the files an undo checks, not a snapshot of the whole work tree.
fn worktree_blobs(
    repo: &Repo,
    git: &GitCli,
    paths: &[String],
) -> Result<Vec<Option<String>>, Error> {
    let mut results: Vec<Option<String>> = vec![None; paths.len()];
    let mut file_indices = Vec::new();
    let mut file_paths = String::new();
    let hash_kind = repo.gix().object_hash();

    for (idx, path) in paths.iter().enumerate() {
        let full = repo.root().join(path);
        let Ok(meta) = fs::symlink_metadata(&full) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            let target = fs::read_link(&full).map_err(read_err)?;
            let bytes = symlink_git_bytes(&target);
            let oid = gix::objs::compute_hash(hash_kind, gix::object::Kind::Blob, &bytes)
                .map_err(read_err)?;
            results[idx] = Some(oid.to_string());
        } else if meta.is_dir() {
            if let Ok(sub) = gix::open(&full)
                && let Ok(head_id) = sub.head_id()
            {
                results[idx] = Some(head_id.detach().to_string());
            }
        } else if meta.is_file() {
            file_indices.push(idx);
            let line = if path.starts_with('"') {
                let mut quoted = quote(path);
                if !quoted.starts_with('"') {
                    quoted = format!("\"{quoted}\"");
                }
                quoted
            } else {
                quote(path)
            };
            file_paths.push_str(&line);
            file_paths.push('\n');
        }
    }

    if !file_indices.is_empty() {
        let out = git.run(
            repo.root(),
            &["hash-object", "--stdin-paths"],
            Some(file_paths.as_bytes()),
        )?;
        let mut lines = out.lines();
        for idx in file_indices {
            results[idx] = lines.next().map(str::to_owned);
        }
    }
    Ok(results)
}

/// The blob `path` has in snapshot `tree`, `None` when the file wasn't there.
fn blob_in(repo: &Repo, tree: &str, path: &str) -> Result<Option<String>, Error> {
    let gix = repo.gix();
    let id = gix::ObjectId::from_hex(tree.as_bytes()).map_err(read_err)?;
    let tree = gix.find_tree(id).map_err(read_err)?;
    Ok(tree
        .lookup_entry_by_path(path)
        .map_err(read_err)?
        .map(|e| e.object_id().to_string()))
}

/// git's own `.git/index.lock`, held while an undo or redo moves anything, so a
/// git running at the same time fails instead of racing us. Dropped without
/// [`IndexLock::commit`], it leaves the index as it was.
struct IndexLock {
    lock: PathBuf,
    index: PathBuf,
    file: Option<fs::File>,
}

impl IndexLock {
    fn take(git_dir: &Path) -> Result<Self, Error> {
        let lock = git_dir.join("index.lock");
        let file = match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&lock)
        {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                return Err(Error::Refused(
                    "another git process is using the index (.git/index.lock exists)".into(),
                ));
            }
            Err(e) => return Err(read_err(e)),
        };
        Ok(Self {
            lock,
            index: git_dir.join("index"),
            file: Some(file),
        })
    }

    /// Replaces the index with `bytes`, or deletes it for `None`.
    fn commit(mut self, bytes: Option<&[u8]>) -> Result<(), Error> {
        let Some(mut file) = self.file.take() else {
            return Err(Error::Read("index lock committed twice".into()));
        };
        let written = match bytes {
            Some(bytes) => file.write_all(bytes).and_then(|()| file.sync_all()),
            None => Ok(()),
        };
        drop(file);
        written.map_err(read_err)?;
        match bytes {
            Some(_) => rename_with_retry(&self.lock, &self.index).map_err(read_err),
            None => match fs::remove_file(&self.index) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(read_err(e)),
                _ => Ok(()),
            },
        }
    }
}

fn rename_with_retry(from: &Path, to: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        const BACKOFF_MS: [u64; 5] = [10, 20, 40, 80, 160];
        for delay in BACKOFF_MS {
            match fs::rename(from, to) {
                Ok(()) => return Ok(()),
                Err(e)
                    if e.kind() == std::io::ErrorKind::PermissionDenied
                        || matches!(e.raw_os_error(), Some(5 | 32 | 33)) =>
                {
                    std::thread::sleep(std::time::Duration::from_millis(delay));
                }
                Err(e) => return Err(e),
            }
        }
    }
    fs::rename(from, to)
}

impl Drop for IndexLock {
    fn drop(&mut self) {
        self.file = None;
        match fs::remove_file(&self.lock) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                eprintln!("gitgud: cannot remove {}: {e}", self.lock.display());
            }
            _ => {}
        }
    }
}

/// Moves HEAD's branch, the rebased branch, every branch the entry moved and
/// the stash to where `to` has them, in one `update-ref` transaction: either
/// all of them move or none does.
fn move_refs(
    repo: &Repo,
    git: &GitCli,
    from: &State,
    to: &State,
    moved: &[String],
    stash_moved: bool,
    message: &str,
) -> Result<(), Error> {
    let mut tx = RefTransaction::default();
    let here = head_state(repo)?;
    let mut switch_to = None;
    let mut detach_at = None;
    match &to.head {
        HeadState::Branch { name, tip } => {
            let now = match &here {
                HeadState::Branch { name: n, tip } if n == name => tip.clone(),
                _ => branch_tip(repo, name)?,
            };
            tx.set(name, tip.as_deref(), now.as_deref(), false);
            if !matches!(&here, HeadState::Branch { name: n, .. } if n == name) {
                switch_to = Some(name);
            }
        }
        HeadState::Detached { id } => match &here {
            HeadState::Detached { id: now } => tx.set("HEAD", Some(id), Some(now), true),
            // git refuses to detach HEAD in the transaction that moves its branch.
            HeadState::Branch { .. } => detach_at = Some(id),
        },
    }
    if let Some((name, Some(tip))) = &to.rebasing {
        let now = branch_tip(repo, name)?;
        tx.set(name, Some(tip), now.as_deref(), false);
    }
    for name in moved {
        let now = branch_tip(repo, name)?;
        tx.set(name, tip_in(to, name), now.as_deref(), false);
    }
    if stash_moved {
        let now = branch_tip(repo, "refs/stash")?;
        tx.set("refs/stash", to.stash_ref.as_deref(), now.as_deref(), true);
    }
    let stdin = tx.into_stdin();
    let mut ran_tx = false;
    if !stdin.is_empty() {
        git.run(
            repo.root(),
            &["update-ref", "-m", message, "--stdin"],
            Some(stdin.as_bytes()),
        )?;
        ran_tx = true;
    }
    if let Some(name) = switch_to
        && let Err(err) = git.run(
            repo.root(),
            &["symbolic-ref", "-m", message, "HEAD", name],
            None,
        )
    {
        if ran_tx {
            let _ = move_refs_best_effort(repo, git, from, moved, stash_moved, message);
        }
        return Err(err);
    }
    if let Some(id) = detach_at
        && let Err(err) = git.run(
            repo.root(),
            &["update-ref", "--no-deref", "-m", message, "HEAD", id],
            None,
        )
    {
        let _ = move_refs_best_effort(repo, git, from, moved, stash_moved, message);
        return Err(err);
    }
    Ok(())
}

fn move_refs_best_effort(
    repo: &Repo,
    git: &GitCli,
    to: &State,
    moved: &[String],
    stash_moved: bool,
    message: &str,
) -> Result<(), Error> {
    let mut tx = RefTransaction::default();
    let here = head_state(repo)?;
    let mut switch_to = None;
    let mut detach_at = None;
    match &to.head {
        HeadState::Branch { name, tip } => {
            let now = match &here {
                HeadState::Branch { name: n, tip } if n == name => tip.clone(),
                _ => branch_tip(repo, name)?,
            };
            tx.set(name, tip.as_deref(), now.as_deref(), false);
            if !matches!(&here, HeadState::Branch { name: n, .. } if n == name) {
                switch_to = Some(name);
            }
        }
        HeadState::Detached { id } => match &here {
            HeadState::Detached { id: now } => tx.set("HEAD", Some(id), Some(now), true),
            HeadState::Branch { .. } => detach_at = Some(id),
        },
    }
    if let Some((name, Some(tip))) = &to.rebasing {
        let now = branch_tip(repo, name)?;
        tx.set(name, Some(tip), now.as_deref(), false);
    }
    for name in moved {
        let now = branch_tip(repo, name)?;
        tx.set(name, tip_in(to, name), now.as_deref(), false);
    }
    if stash_moved {
        let now = branch_tip(repo, "refs/stash")?;
        tx.set("refs/stash", to.stash_ref.as_deref(), now.as_deref(), true);
    }
    let stdin = tx.into_stdin();
    if !stdin.is_empty() {
        git.run(
            repo.root(),
            &["update-ref", "-m", message, "--stdin"],
            Some(stdin.as_bytes()),
        )?;
    }
    if let Some(name) = switch_to {
        git.run(
            repo.root(),
            &["symbolic-ref", "-m", message, "HEAD", name],
            None,
        )?;
    }
    if let Some(id) = detach_at {
        git.run(
            repo.root(),
            &["update-ref", "--no-deref", "-m", message, "HEAD", id],
            None,
        )?;
    }
    Ok(())
}

/// `git update-ref --stdin` commands, each ref at most once (the first wins).
#[derive(Default)]
struct RefTransaction {
    deref_lines: String,
    no_deref_lines: String,
    queued: HashSet<String>,
}

impl RefTransaction {
    /// Moves `name` from `now` to `target` (`None`: absent), checking `now`.
    fn set(&mut self, name: &str, target: Option<&str>, now: Option<&str>, no_deref: bool) {
        if target == now || !self.queued.insert(name.to_owned()) {
            return;
        }
        let line = match (target, now) {
            (Some(t), Some(n)) => format!("update {name} {t} {n}\n"),
            (Some(t), None) => format!("create {name} {t}\n"),
            (None, Some(n)) => format!("delete {name} {n}\n"),
            (None, None) => return,
        };
        if no_deref {
            self.no_deref_lines.push_str(&line);
        } else {
            self.deref_lines.push_str(&line);
        }
    }

    fn into_stdin(self) -> String {
        let mut out = self.deref_lines;
        if !self.no_deref_lines.is_empty() {
            out.push_str("option no-deref\n");
            out.push_str(&self.no_deref_lines);
        }
        out
    }
}

/// Puts `.git/logs/refs/stash` back, so the stash list matches `to`.
fn restore_stash_log(repo: &Repo, to: &State) -> Result<(), Error> {
    let log_path = repo.gix().common_dir().join("logs/refs/stash");
    match &to.stash_log {
        Some(log) => {
            crate::atomic_file::write_atomic(&log_path, log.as_bytes(), true).map_err(read_err)
        }
        None => match fs::remove_file(&log_path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(read_err(e)),
            _ => Ok(()),
        },
    }
}

/// Puts `paths` in the work tree back as snapshot `tree` had them: rewritten
/// through git (so eol and filters apply), or deleted where the tree has none.
fn restore_files(repo: &Repo, git: &GitCli, tree: &str, paths: &[String]) -> Result<(), Error> {
    let mut present = Vec::new();
    for path in paths {
        if blob_in(repo, tree, path)?.is_some() {
            present.push(path.as_str());
        } else {
            remove_worktree_path(&repo.root().join(path)).map_err(read_err)?;
        }
    }
    if present.is_empty() {
        return Ok(());
    }
    let source = format!("--source={tree}");
    git.run(
        repo.root(),
        &[
            "--literal-pathspecs",
            "restore",
            &source,
            "--worktree",
            "--pathspec-from-file=-",
            "--pathspec-file-nul",
        ],
        Some(present.join("\0").as_bytes()),
    )
    .map(drop)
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
    let gix = repo.gix();
    let platform = gix.references().map_err(read_err)?;
    let mut tips = Vec::new();
    for r in platform.local_branches().map_err(read_err)? {
        let r = r.map_err(|e| Error::Read(e.to_string()))?;
        if let Some(id) = r.target().try_id() {
            tips.push((r.name().as_bstr().to_string(), id.to_hex().to_string()));
        }
    }
    tips.sort();
    Ok(tips)
}

/// What an index stages, ignoring the stat data `git status` rewrites.
fn index_entries(
    path: &Path,
    hash_kind: gix::hash::Kind,
) -> Result<Vec<(String, String, u32, u32)>, Error> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let file =
        gix::index::File::at(path, hash_kind, false, Default::default()).map_err(read_err)?;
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

const MAX_LFS_POINTER_BYTES: u64 = 512;

fn oplog_only_lfs_bytes(repo: &Repo, entries: &[Entry], prune_end: usize) -> (u64, u64) {
    let gix = &repo.gix();
    let lfs_objects_dir = gix.common_dir().join("lfs").join("objects");
    if !lfs_objects_dir.is_dir() {
        return (0, 0);
    }

    let mut blob_cache: HashMap<gix::ObjectId, Option<String>> = HashMap::new();
    let mut prunable_trees_seen = HashSet::new();
    let mut kept_trees_seen = HashSet::new();
    let mut prunable_oids = HashSet::new();
    let mut kept_oids = HashSet::new();

    for e in &entries[..prune_end] {
        collect_state_lfs_oids(
            gix,
            &e.before,
            &mut prunable_trees_seen,
            &mut blob_cache,
            &mut prunable_oids,
        );
        collect_state_lfs_oids(
            gix,
            &e.after,
            &mut prunable_trees_seen,
            &mut blob_cache,
            &mut prunable_oids,
        );
    }
    for e in &entries[prune_end..] {
        collect_state_lfs_oids(
            gix,
            &e.before,
            &mut kept_trees_seen,
            &mut blob_cache,
            &mut kept_oids,
        );
        collect_state_lfs_oids(
            gix,
            &e.after,
            &mut kept_trees_seen,
            &mut blob_cache,
            &mut kept_oids,
        );
    }

    let mut snapshot_sizes: HashMap<String, u64> = HashMap::new();
    for oid in prunable_oids.iter().chain(kept_oids.iter()) {
        if snapshot_sizes.contains_key(oid) || oid.len() < 4 {
            continue;
        }
        let obj_path = lfs_objects_dir.join(&oid[..2]).join(&oid[2..4]).join(oid);
        if let Ok(meta) = fs::metadata(obj_path)
            && meta.is_file()
        {
            snapshot_sizes.insert(oid.clone(), meta.len());
        }
    }
    if snapshot_sizes.is_empty() {
        return (0, 0);
    }

    // Cheap check first: remove any LFS OIDs still present in `.git/index`.
    let mut still_wanted: HashSet<String> = snapshot_sizes.keys().cloned().collect();
    if let Ok(index) = repo.cached_index() {
        for entry in index.entries() {
            if let Some(oid) = blob_lfs_oid(gix, entry.id, &mut blob_cache) {
                still_wanted.remove(&oid);
                if still_wanted.is_empty() {
                    return (0, 0);
                }
            }
        }
    }

    // Walking history is the slow part; cache per-OID reachability by non-gitgud ref tips
    // (never invalidated on unrelated `.git/index` or `.git/config` mtime changes).
    let key = ref_tips_key(gix);
    let mut cached_map = {
        let kept = repo
            .oplog_only_lfs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match kept.as_ref() {
            Some((k, map)) if *k == key => map.clone(),
            _ => HashMap::new(),
        }
    };
    let uncached: HashSet<String> = still_wanted
        .iter()
        .filter(|oid| !cached_map.contains_key(*oid))
        .cloned()
        .collect();
    if !uncached.is_empty() {
        let still_unreachable = unreachable_lfs_refs(gix, uncached.clone(), &mut blob_cache);
        let mut kept = repo
            .oplog_only_lfs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !matches!(kept.as_ref(), Some((k, _)) if *k == key) {
            *kept = Some((key, HashMap::new()));
        }
        let (_, map) = kept.as_mut().expect("just set");
        for oid in uncached {
            map.insert(oid.clone(), !still_unreachable.contains(&oid));
        }
        cached_map = map.clone();
    }

    let remaining: HashSet<String> = still_wanted
        .into_iter()
        .filter(|oid| !cached_map.get(oid).copied().unwrap_or(false))
        .collect();

    let total_lfs: u64 = remaining
        .iter()
        .filter_map(|oid| snapshot_sizes.get(oid))
        .copied()
        .sum();
    let reclaimable_lfs: u64 = remaining
        .iter()
        .filter(|oid| prunable_oids.contains(*oid) && !kept_oids.contains(*oid))
        .filter_map(|oid| snapshot_sizes.get(oid))
        .copied()
        .sum();
    (total_lfs, reclaimable_lfs)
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

/// Hash of non-`refs/gitgud/` ref targets + HEAD tip (independent of index/config mtime).
fn ref_tips_key(gix: &gix::Repository) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let mut tips: Vec<(String, String)> = Vec::new();
    if let Ok(refs) = gix.references()
        && let Ok(iter) = refs.all()
    {
        for r in iter.flatten() {
            if r.name().as_bstr().starts_with(b"refs/gitgud/") {
                continue;
            }
            tips.push((r.name().as_bstr().to_string(), format!("{:?}", r.target())));
        }
    }
    tips.sort();
    tips.hash(&mut h);
    gix.head_id().ok().map(|id| id.detach()).hash(&mut h);
    h.finish()
}

/// Which of `remaining` (LFS oids) no non-`refs/gitgud/` ref's history reaches.
/// Checks tip trees breadth-first before walking older parent commits.
fn unreachable_lfs_refs(
    gix: &gix::Repository,
    mut remaining: HashSet<String>,
    blob_cache: &mut HashMap<gix::ObjectId, Option<String>>,
) -> HashSet<String> {
    let mut commit_queue = std::collections::VecDeque::new();
    let mut live_tree_stack = Vec::new();
    if let Ok(head_id) = gix.head_id() {
        commit_queue.push_back(head_id.detach());
    }
    if let Ok(refs) = gix.references()
        && let Ok(iter) = refs.all()
    {
        for mut r in iter.flatten() {
            if r.name().as_bstr().starts_with(b"refs/gitgud/") {
                continue;
            }
            let Ok(id) = r.peel_to_id() else {
                continue;
            };
            let oid = id.detach();
            let Ok(header) = gix.find_header(oid) else {
                continue;
            };
            match header.kind() {
                gix::object::Kind::Commit => commit_queue.push_back(oid),
                gix::object::Kind::Tree => live_tree_stack.push(oid),
                gix::object::Kind::Blob => {
                    if let Some(lfs_oid) = blob_lfs_oid(gix, oid, blob_cache) {
                        remaining.remove(&lfs_oid);
                    }
                }
                gix::object::Kind::Tag => {}
            }
        }
    }

    let mut visited_commits = HashSet::new();
    let mut live_trees_seen = HashSet::new();
    if !remaining.is_empty() && !live_tree_stack.is_empty() {
        walk_trees_for_lfs(
            gix,
            &mut live_tree_stack,
            &mut live_trees_seen,
            blob_cache,
            |lfs_oid| {
                remaining.remove(lfs_oid);
                !remaining.is_empty()
            },
        );
    }
    while let Some(commit_id) = commit_queue.pop_front() {
        if remaining.is_empty() {
            break;
        }
        if !visited_commits.insert(commit_id) {
            continue;
        }
        let Ok(commit) = gix.find_commit(commit_id) else {
            continue;
        };
        if let Ok(tree_id) = commit.tree_id() {
            live_tree_stack.push(tree_id.detach());
            walk_trees_for_lfs(
                gix,
                &mut live_tree_stack,
                &mut live_trees_seen,
                blob_cache,
                |lfs_oid| {
                    remaining.remove(lfs_oid);
                    !remaining.is_empty()
                },
            );
            if remaining.is_empty() {
                break;
            }
        }
        for parent_id in commit.parent_ids() {
            commit_queue.push_back(parent_id.detach());
        }
    }
    remaining
}

fn collect_state_lfs_oids(
    gix: &gix::Repository,
    state: &State,
    seen_trees: &mut HashSet<gix::ObjectId>,
    blob_cache: &mut HashMap<gix::ObjectId, Option<String>>,
    out: &mut HashSet<String>,
) {
    let Some(tree_hex) = &state.worktree else {
        return;
    };
    let Ok(tree_id) = gix::ObjectId::from_hex(tree_hex.as_bytes()) else {
        return;
    };
    let mut stack = vec![tree_id];
    walk_trees_for_lfs(gix, &mut stack, seen_trees, blob_cache, |oid| {
        out.insert(oid.to_owned());
        true
    });
}

fn walk_trees_for_lfs(
    gix: &gix::Repository,
    tree_stack: &mut Vec<gix::ObjectId>,
    seen_trees: &mut HashSet<gix::ObjectId>,
    blob_cache: &mut HashMap<gix::ObjectId, Option<String>>,
    mut on_lfs: impl FnMut(&str) -> bool,
) {
    while let Some(tree_id) = tree_stack.pop() {
        if !seen_trees.insert(tree_id) {
            continue;
        }
        let Ok(tree) = gix.find_tree(tree_id) else {
            continue;
        };
        for entry in tree.iter().flatten() {
            if entry.mode().is_tree() {
                tree_stack.push(entry.object_id());
            } else if entry.mode().is_blob()
                && let Some(oid) = blob_lfs_oid(gix, entry.object_id(), blob_cache)
                && !on_lfs(&oid)
            {
                return;
            }
        }
    }
}

fn blob_lfs_oid(
    gix: &gix::Repository,
    id: gix::ObjectId,
    blob_cache: &mut HashMap<gix::ObjectId, Option<String>>,
) -> Option<String> {
    if let Some(cached) = blob_cache.get(&id) {
        return cached.clone();
    }
    let header_ok = gix
        .find_header(id)
        .is_ok_and(|h| h.kind() == gix::object::Kind::Blob && h.size() <= MAX_LFS_POINTER_BYTES);
    let parsed = if header_ok {
        gix.find_blob(id)
            .ok()
            .and_then(|blob| crate::lfs::parse_lfs_pointer(&blob.data).map(|(oid, _)| oid))
    } else {
        None
    };
    blob_cache.insert(id, parsed.clone());
    parsed
}

fn referenced_index_files<'a>(entries: impl Iterator<Item = &'a Entry>) -> HashSet<&'a str> {
    entries
        .flat_map(|e| e.before.index.iter().chain(&e.after.index))
        .map(String::as_str)
        .collect()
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

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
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

    fn oplog() -> (tempfile::TempDir, OpLog) {
        let tmp = tempfile::tempdir().unwrap();
        let log = OpLog {
            dir: tmp.path().to_owned(),
            git_dir: tmp.path().to_owned(),
        };
        (tmp, log)
    }

    #[test]
    fn prunes_only_entries_that_are_both_old_and_beyond_the_count() {
        let (tmp, log) = oplog();
        let old = now() - KEEP_SECONDS - 60;
        let mut entries: Vec<Entry> = (0..KEEP_ENTRIES as u64 + 5)
            .map(|i| entry(i, old, tmp.path()))
            .collect();

        log.prune(&mut entries);

        assert_eq!(entries.len(), KEEP_ENTRIES);
        assert_eq!(entries[0].id, 5);
        assert!(
            !tmp.path().join("0-before.index").exists(),
            "pruned index copies are deleted"
        );
        assert!(tmp.path().join("5-before.index").exists());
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
        let (tmp, log) = oplog();
        let mut entries: Vec<Entry> = (0..KEEP_ENTRIES as u64 + 5)
            .map(|i| entry(i, now(), tmp.path()))
            .collect();

        log.prune(&mut entries);

        assert_eq!(entries.len(), KEEP_ENTRIES + 5);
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
}
