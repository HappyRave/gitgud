mod lfs_usage;
mod restore;
mod retention;
mod state;

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::cli::GitCli;
use crate::clock::now_secs;
use crate::oplog_files::{OpLogFiles, is_packed, paths_name};
use crate::paths::read_present;
use crate::repo::{Error, Repo, read_err};
use crate::snapshot::Snapshots;
use restore::{
    IndexLock, blob_in, changed, ensure_replaceable, move_refs, place_refs, put_back,
    restore_files, restore_stash_log, worktree_blobs,
};
pub use retention::{KEEP_ENTRIES, KEEP_SECONDS};
use retention::{all_kept_snapshot_trees, kept_snapshot_trees};
pub use state::index_entries;
use state::{MergeContent, State, branch_tip, head_state, moved_branches, stash_log, tip_in};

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
        let index_now = read_present(&self.git_dir.join("index"))?;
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
        let index_now = read_present(&self.git_dir.join("index"))?.unwrap_or_default();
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
                && stash_log(repo)? == expected.stash_log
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
        load_entries(&self.files.path("log.json"))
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

fn load_entries(log_path: &Path) -> Result<Vec<Entry>, Error> {
    match read_present(log_path)? {
        Some(bytes) => serde_json::from_slice(&bytes).map_err(read_err),
        None => Ok(Vec::new()),
    }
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

fn stash_changed(entry: &Entry) -> bool {
    entry.before.stash_ref != entry.after.stash_ref
        || entry.before.stash_log != entry.after.stash_log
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
