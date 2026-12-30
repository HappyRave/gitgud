use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use super::lfs_usage::oplog_only_lfs_bytes;
use super::pending::{PENDING, load_pending};
use super::{Entry, OpLog, OpLogStats, load_entries};
use crate::cli::GitCli;
use crate::clock::now_secs;
use crate::paths::folder_key;
use crate::repo::{Error, Repo, read_err};
use crate::snapshot::{Snapshots, pinned_trees, snapshot_ref_for_dir};

/// Entries are kept for at least this long...
pub const KEEP_SECONDS: i64 = 30 * 24 * 60 * 60;
/// ...or at least this many, whichever keeps more (spec §3.3).
pub const KEEP_ENTRIES: usize = 2000;
/// Past this size the oldest entries go, whatever their age...
const KEEP_BYTES: u64 = 500 * 1024 * 1024;
/// ...but never the newest ones.
const KEEP_NEWEST: usize = 50;

impl OpLog {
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

    /// Prunes entries exceeding both `keep_min` and `max_age_secs`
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
        let _one_gitgud = self.lock()?;
        self.recover_locked(repo, git)?;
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
        let synced = Snapshots::sync_kept(repo, git, &kept_for_sync(repo, &entries)?)?;
        let stats = self.compute_stats(repo, &entries, keep_min, max_age_secs);
        drop(_one_gitgud);
        if changed || synced {
            let _ = git.run(repo.root(), &["gc", "--auto"], None);
        }
        Ok(stats)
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
    pub(super) fn prune_collect(&self, entries: &mut Vec<Entry>) -> Vec<Entry> {
        let end = outgrown(entries, &self.files.sizes(), now_secs() - KEEP_SECONDS);
        entries.drain(..end).collect()
    }

    /// Deletes those of `names` that no entry in `kept` names.
    pub(super) fn remove_unnamed<'a>(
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
}

/// The snapshots another work tree's log needs, the action it is in the middle of included.
fn snapshot_trees_in_log(git_dir: &Path) -> Result<Vec<String>, Error> {
    let dir = git_dir.join("gitgud").join("oplog");
    let pending = load_pending(&dir.join(PENDING))?;
    let mut entries = load_entries(&dir.join("log.json"))?;
    entries.extend(pending.map(|p| p.entry));
    Ok(kept_snapshot_trees(&entries))
}

pub(super) fn kept_snapshot_trees(entries: &[Entry]) -> Vec<String> {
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

pub(super) fn kept_for_sync(repo: &Repo, entries: &[Entry]) -> Result<Vec<String>, Error> {
    let gix_repo = repo.gix();
    let common_dir = gix_repo.common_dir();
    let mut kept = kept_snapshot_trees(entries);
    if folder_key(common_dir) == folder_key(gix_repo.git_dir()) {
        // A linked worktree's own ref may lack some: an older gitgud pinned them to the shared one.
        for dir in other_linked_git_dirs(repo)? {
            let trees = snapshot_trees_in_log(&dir)?;
            if !trees.is_empty() {
                let own = pinned_trees(&gix_repo, &snapshot_ref_for_dir(common_dir, &dir))?;
                kept.extend(trees.into_iter().filter(|tree| !own.contains(tree)));
            }
        }
    }
    Ok(kept)
}

/// The git folders of the linked worktrees, `repo`'s own left out.
fn other_linked_git_dirs(repo: &Repo) -> Result<Vec<PathBuf>, Error> {
    let own = folder_key(repo.gix().git_dir());
    let worktrees = repo.gix().common_dir().join("worktrees");
    let mut dirs = Vec::new();
    if worktrees.is_dir() {
        for entry in std::fs::read_dir(&worktrees).map_err(read_err)? {
            let dir = entry.map_err(read_err)?.path();
            if dir.is_dir() && folder_key(&dir) != own {
                dirs.push(dir);
            }
        }
    }
    Ok(dirs)
}

pub(super) fn all_kept_snapshot_trees(
    repo: &Repo,
    entries: &[Entry],
) -> Result<Vec<String>, Error> {
    let gix_repo = repo.gix();
    let mut all_kept = kept_snapshot_trees(entries);
    let common_dir = gix_repo.common_dir();
    if folder_key(common_dir) != folder_key(gix_repo.git_dir()) {
        all_kept.extend(snapshot_trees_in_log(common_dir)?);
    }
    for dir in other_linked_git_dirs(repo)? {
        all_kept.extend(snapshot_trees_in_log(&dir)?);
    }
    Ok(all_kept)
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

#[cfg(test)]
mod tests {
    use std::fs;

    use super::super::state::{HeadState, State};
    use super::*;
    use crate::oplog_files::OpLogFiles;

    const MB: u64 = 1024 * 1024;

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
            branch_config: Vec::new(),
            stash_ref: None,
            stash_log: None,
            review: None,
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
    fn keeps_recent_entries_past_the_count() {
        let (entries, sizes) = sized(KEEP_ENTRIES as u64 + 5, 1);
        let cutoff = now_secs() - KEEP_SECONDS;
        assert_eq!(
            prune_end(&entries, &sizes, KEEP_ENTRIES, cutoff, KEEP_BYTES),
            0
        );
    }
}
