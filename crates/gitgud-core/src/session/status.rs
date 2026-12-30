use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime};

use super::upkeep::maintenance;
use super::{OpenRepo, Opened, Session, lock};
use crate::oplog::index_entries;
use crate::repo::{Error, Repo};
use crate::watch::{RepoWatcher, WatchDelta, WatchDirty};

#[derive(Clone)]
pub(super) struct CachedStatus {
    pub(super) epoch: u64,
    pub(super) key: StatusKey,
    pub(super) status: crate::repo::Status,
    /// The index's stat data was behind the work tree, and no refresh has caught it up.
    pub(super) stale_stats: bool,
}

/// When a file was last written, and its size; `None` when it isn't there.
pub(super) type FileStamp = Option<(SystemTime, u64)>;

pub(super) fn file_stamp(path: &Path) -> FileStamp {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

/// What a kept status was read against.
#[derive(Clone, PartialEq)]
pub(super) struct StatusKey {
    head: Option<gix::ObjectId>,
    head_name: Option<String>,
    index: FileStamp,
}

impl StatusKey {
    /// Whether HEAD is on the same commit and branch in both; the index may differ.
    pub(super) fn same_head(&self, other: &Self) -> bool {
        self.head == other.head && self.head_name == other.head_name
    }
}

pub(super) fn status_key(repo: &Repo) -> StatusKey {
    let gix_repo = repo.gix();
    let head = gix_repo.head_id().ok().map(gix::Id::detach);
    let head_name = gix_repo
        .head_name()
        .ok()
        .flatten()
        .map(|n| n.as_bstr().to_string());
    StatusKey {
        head,
        head_name,
        index: file_stamp(&gix_repo.index_path()),
    }
}

/// When git's config, `info/attributes` and `info/exclude` were last written: a write that
/// moves none of them, nor the [`StatusKey`], leaves the status as it was.
pub(super) fn status_rules_stamp(repo: &Repo) -> [FileStamp; 3] {
    let common = repo.gix().common_dir().to_owned();
    ["config", "info/attributes", "info/exclude"].map(|f| file_stamp(&common.join(f)))
}

/// A full status, with what tells whether it still holds.
pub(super) struct StatusScan {
    pub(super) epoch: u64,
    pub(super) before: StatusKey,
    pub(super) after: StatusKey,
    pub(super) status: crate::repo::Status,
    pub(super) stale_stats: bool,
}

impl StatusScan {
    pub(super) fn read(repo: &Repo, dirty: &Mutex<WatchDirty>) -> Result<Self, Error> {
        let epoch = lock(dirty).epoch();
        let before = status_key(repo);
        let (status, stale_stats) = repo.status_with_stale_check()?;
        Ok(Self {
            epoch,
            before,
            after: status_key(repo),
            status,
            stale_stats,
        })
    }
}

fn normalize_scope_path(path: &str) -> std::borrow::Cow<'_, str> {
    if cfg!(windows) && path.chars().any(|c| c.is_uppercase()) {
        std::borrow::Cow::Owned(path.to_lowercase())
    } else {
        std::borrow::Cow::Borrowed(path)
    }
}

fn matches_any_scope(path: &str, scope_set: &HashSet<std::borrow::Cow<'_, str>>) -> bool {
    if scope_set.is_empty() {
        return false;
    }
    let norm = normalize_scope_path(path);
    if scope_set.contains(norm.as_ref()) {
        return true;
    }
    norm.match_indices('/')
        .any(|(i, _)| scope_set.contains(&norm[..i]))
}

pub(super) fn patch_status_entries(
    entries: &mut Vec<crate::repo::Entry>,
    scopes: &[String],
    fresh: Vec<crate::repo::Entry>,
) {
    let fresh_paths: HashSet<&str> = fresh.iter().map(|f| f.path.as_str()).collect();
    let scope_set: HashSet<std::borrow::Cow<'_, str>> =
        scopes.iter().map(|s| normalize_scope_path(s)).collect();
    entries.retain(|e| {
        !fresh_paths.contains(e.path.as_str()) && !matches_any_scope(&e.path, &scope_set)
    });
    entries.extend(fresh);
    entries.sort_by(|a, b| a.path.cmp(&b.path));
}

pub(super) struct InvalidateOnDrop<'a> {
    pub(super) cache: &'a Mutex<Option<CachedStatus>>,
    pub(super) dirty: Option<Arc<Mutex<WatchDirty>>>,
    pub(super) armed: bool,
}

impl<'a> InvalidateOnDrop<'a> {
    pub(super) fn new(
        cache: &'a Mutex<Option<CachedStatus>>,
        dirty: Option<Arc<Mutex<WatchDirty>>>,
    ) -> (Self, u64) {
        let enter_epoch = dirty.as_ref().map_or(0, |d| lock(d).mark_full());
        *lock(cache) = None;
        (
            Self {
                cache,
                dirty,
                armed: true,
            },
            enter_epoch,
        )
    }

    pub(super) fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for InvalidateOnDrop<'_> {
    fn drop(&mut self) {
        if self.armed {
            if let Some(d) = &self.dirty {
                lock(d).mark_full();
            }
            *lock(self.cache) = None;
        }
    }
}

struct StatRefreshSlotGuard {
    active: Arc<Mutex<HashSet<PathBuf>>>,
    key: PathBuf,
}

impl Drop for StatRefreshSlotGuard {
    fn drop(&mut self) {
        lock(&self.active).remove(&self.key);
    }
}

type StagedEntries = Vec<(String, String, u32, u32)>;

/// What the index on disk stages, without its stat data.
fn staged_entries(repo: &Repo) -> Option<StagedEntries> {
    let gix = repo.gix();
    let bytes = std::fs::read(gix.index_path()).ok()?;
    index_entries(&bytes, gix.object_hash()).ok()
}

/// Whether HEAD, its branch or what's staged moved since `staged_before` was read:
/// a stat refresh that only rewrote stat data moved nothing.
fn moved_meanwhile(repo: &Repo, staged_before: Option<&StagedEntries>, key: &StatusKey) -> bool {
    staged_before.is_none()
        || staged_entries(repo).as_ref() != staged_before
        || !status_key(repo).same_head(key)
}

/// Adds the files edited since `epoch` to `paths` and returns the epoch that covers
/// them; `None` when only a full scan can tell.
pub(super) fn add_edits_since(
    paths: &mut Vec<String>,
    dirty: &Mutex<WatchDirty>,
    epoch: u64,
) -> Option<u64> {
    let dirty = lock(dirty);
    match dirty.changes_since(epoch) {
        WatchDelta::Unchanged => {}
        WatchDelta::Paths(edited) => {
            for path in edited {
                if !paths.contains(&path) {
                    paths.push(path);
                }
            }
        }
        WatchDelta::FullRescan => return None,
    }
    Some(dirty.epoch())
}

impl Session {
    /// Reads working-copy status of repo `id` and records a local latency sample.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Read`].
    pub fn repo_status(&self, id: u32) -> Result<crate::repo::Status, Error> {
        let started = Instant::now();
        let open = self.get(id)?;
        let status = self.read_status_cached(&open, &open.repo)?;
        self.record_timing("status", started);
        Ok(status)
    }

    /// How many files of repo `id` changed, read like [`Session::repo_status`] but never
    /// starting the index stat refresh, whose `index.lock` a git the user runs meanwhile
    /// would trip on; the next status read does it. For each outside change, on every
    /// open repo.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Read`].
    pub fn change_count(&self, id: u32) -> Result<usize, Error> {
        let open = self.get(id)?;
        Ok(self
            .read_status_with(&open, &open.repo, false)?
            .entries
            .len())
    }

    pub(super) fn read_status_cached(
        &self,
        open: &OpenRepo,
        repo: &Repo,
    ) -> Result<crate::repo::Status, Error> {
        self.read_status_with(open, repo, true)
    }

    /// Whether an index stat refresh (and its `index.lock`) may still be under way, for
    /// tests that run git themselves next.
    #[cfg(feature = "test-util")]
    #[must_use]
    pub fn refreshing_index_stats(&self) -> bool {
        !lock(&self.index_stat_refreshes).is_empty()
    }

    fn read_status_with(
        &self,
        open: &OpenRepo,
        repo: &Repo,
        refresh_stats: bool,
    ) -> Result<crate::repo::Status, Error> {
        let Some(dirty_arc) = open.slot.watch(RepoWatcher::dirty) else {
            // Standalone / unwatched repos never serve cached status so direct disk edits in tests stay visible.
            return repo.status();
        };
        let _one_read = lock(&open.slot.reading_status);
        let epoch_before = lock(&dirty_arc).epoch();
        let key = status_key(repo);
        let cached_snapshot = lock(&open.slot.status)
            .as_ref()
            .filter(|c| c.key == key)
            .cloned();
        if let Some(cached) = cached_snapshot {
            let delta = lock(&dirty_arc).changes_since(cached.epoch);
            match delta {
                WatchDelta::Unchanged => {
                    if cached.stale_stats && refresh_stats {
                        self.maybe_refresh_index_stats(open, dirty_arc, cached.epoch, key);
                    }
                    return Ok(cached.status);
                }
                WatchDelta::Paths(paths) => {
                    let mut patched = cached.status;
                    let (fresh, has_stale_stats) = repo.status_entries_of_checked(&paths)?;
                    patch_status_entries(&mut patched.entries, &paths, fresh);
                    if lock(&dirty_arc).epoch() == epoch_before && status_key(repo) == key {
                        let kept = CachedStatus {
                            epoch: epoch_before,
                            key,
                            status: patched.clone(),
                            stale_stats: has_stale_stats || cached.stale_stats,
                        };
                        self.store_status(open, dirty_arc, kept, refresh_stats);
                    }
                    return Ok(patched);
                }
                WatchDelta::FullRescan => {}
            }
        }
        let scan = StatusScan::read(repo, &dirty_arc)?;
        let status = scan.status.clone();
        self.keep_status(open, dirty_arc, scan, refresh_stats);
        Ok(status)
    }

    /// Caches `scan` unless something moved since it began; stale stat data is
    /// refreshed when `refresh_stats`, else left marked for the next read.
    pub(super) fn keep_status(
        &self,
        open: &OpenRepo,
        dirty: Arc<Mutex<WatchDirty>>,
        scan: StatusScan,
        refresh_stats: bool,
    ) {
        let StatusScan {
            epoch,
            before,
            after,
            status,
            stale_stats,
        } = scan;
        if lock(&dirty).epoch() != epoch || !after.same_head(&before) {
            return;
        }
        let kept = CachedStatus {
            epoch,
            key: after,
            status,
            stale_stats,
        };
        self.store_status(open, dirty, kept, refresh_stats);
    }

    fn store_status(
        &self,
        open: &OpenRepo,
        dirty: Arc<Mutex<WatchDirty>>,
        kept: CachedStatus,
        refresh_stats: bool,
    ) {
        let (epoch, stale) = (kept.epoch, kept.stale_stats);
        let key = kept.key.clone();
        *lock(&open.slot.status) = Some(kept);
        lock(&dirty).prune_through(epoch);
        if stale && refresh_stats {
            self.maybe_refresh_index_stats(open, dirty, epoch, key);
        }
    }

    pub(super) fn maybe_refresh_index_stats(
        &self,
        open: &OpenRepo,
        dirty: Arc<Mutex<WatchDirty>>,
        expected_epoch: u64,
        expected: StatusKey,
    ) {
        let Ok(git) = self.git() else {
            return;
        };
        {
            let mut active = lock(&self.index_stat_refreshes);
            if !active.insert(open.slot.root_key.clone()) {
                return;
            }
        }
        let guard = StatRefreshSlotGuard {
            active: self.index_stat_refreshes.clone(),
            key: open.slot.root_key.clone(),
        };
        // Quiet: the refresh rewrites the index itself, so it checks what's staged instead.
        let refs_paused = open.slot.watch(RepoWatcher::pause_refs_quiet);
        let slot = open.slot.clone();
        let repo = open.repo.clone();
        let jobs = self.jobs.clone();
        std::thread::spawn(move || {
            let _only_one = guard;
            let _refs_paused = refs_paused;
            let Ok(_one_writer) = slot.folder.writing.try_lock() else {
                return;
            };
            if lock(&dirty).epoch() != expected_epoch || !status_key(&repo).same_head(&expected) {
                return;
            }
            let staged_before = staged_entries(&repo);
            // Its job keeps the error.
            let res = jobs.run(maintenance(&repo, "Refresh index stats"), |_| {
                git.run_status(repo.root(), &["update-index", "-q", "--refresh"], None)
            });
            if moved_meanwhile(&repo, staged_before.as_ref(), &expected) {
                // Something else staged or committed meanwhile (its events were quiet): read again.
                *lock(&slot.status) = None;
                slot.report_change();
                return;
            }
            // Exit 0 (clean) or 1 (refreshed with unstaged changes) succeeded; 128 (e.g. index.lock) did not.
            if matches!(res, Ok((0 | 1, _, _))) && lock(&dirty).epoch() == expected_epoch {
                let mut cache = lock(&slot.status);
                if let Some(cached) = cache.as_mut()
                    && cached.epoch == expected_epoch
                    && cached.key.same_head(&expected)
                {
                    cached.key.index = file_stamp(&repo.gix().index_path());
                    cached.stale_stats = false;
                }
            }
        });
    }

    /// Lines added and removed per changed file in repo `id`, line-ending-only changes flagged.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or git / read failures.
    pub fn change_stats(&self, id: u32) -> Result<crate::change_stats::ChangeStats, Error> {
        let open = self.get(id)?;
        let status = self.read_status_cached(&open, &open.repo)?;
        crate::change_stats::change_stats(&*self.git()?, &open.repo, &status)
    }

    /// See [`crate::preview::file_stamp`].
    ///
    /// # Errors
    /// As [`crate::preview::file_stamp`].
    pub fn file_stamp(&self, id: u32, path: &str) -> Result<String, Error> {
        let open = self.get(id)?;
        let status = self.read_status_cached(&open, &open.repo)?;
        crate::preview::file_stamp(&open.repo, path, &status)
    }

    /// Refreshes index stat metadata (`git update-index -q --refresh`) and reloads status.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Command`].
    pub fn refresh_index(&self, id: u32) -> Result<Opened, Error> {
        let started = Instant::now();
        self.exclusive(id, "Refresh the index", |open, git| {
            open.repo.refresh_index(git)
        })?;
        self.record_timing("refresh_index", started);
        self.refresh(id)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn patch_status_entries_handles_prefix_reverts_and_case() {
        use crate::repo::{Change, Entry, EntryKind};

        let entry = |path: &str, wt: Change| Entry {
            path: path.into(),
            kind: EntryKind::Tracked,
            index: None,
            worktree: Some(wt),
            lfs: false,
        };
        let mut entries = vec![
            entry("a.txt", Change::Modified),
            entry("dir/keep.txt", Change::Modified),
            entry("other/b.txt", Change::Modified),
        ];

        // Scoping "dir" clears "dir/keep.txt" and inserts sorted fresh items; scoping "a.txt" with empty fresh removes it.
        patch_status_entries(
            &mut entries,
            &["dir".into(), "a.txt".into()],
            vec![entry("dir/new.txt", Change::Added)],
        );
        let paths: Vec<&str> = entries.iter().map(|e| e.path.as_str()).collect();
        assert_eq!(paths, vec!["dir/new.txt", "other/b.txt"]);

        let mut scoped = vec![
            entry("Assets/Sub/File.cs", Change::Modified),
            entry("Assets/File.cs", Change::Modified),
            entry("assets2/File.cs", Change::Modified),
        ];
        patch_status_entries(
            &mut scoped,
            &["assets/sub".into(), "assets/file.cs".into()],
            Vec::new(),
        );
        let remaining: Vec<&str> = scoped.iter().map(|e| e.path.as_str()).collect();
        if cfg!(windows) {
            assert_eq!(remaining, vec!["assets2/File.cs"]);
        } else {
            assert_eq!(
                remaining,
                vec!["Assets/File.cs", "Assets/Sub/File.cs", "assets2/File.cs"]
            );
        }

        // Non-prefix boundary: scoping "assets" must not remove "assets2/File.cs".
        let mut boundary = vec![
            entry("assets/Sub/File.cs", Change::Modified),
            entry("assets2/File.cs", Change::Modified),
        ];
        patch_status_entries(&mut boundary, &["assets".into()], Vec::new());
        let boundary_paths: Vec<&str> = boundary.iter().map(|e| e.path.as_str()).collect();
        assert_eq!(boundary_paths, vec!["assets2/File.cs"]);

        // Large batch exercises linear set-based matching across hundreds of entries and scopes.
        let mut big: Vec<Entry> = (0..500)
            .map(|i| entry(&format!("dir/{i}/file.txt"), Change::Modified))
            .collect();
        let big_scopes: Vec<String> = (0..250).map(|i| format!("dir/{}", i * 2)).collect();
        let big_fresh: Vec<Entry> = (0..100)
            .map(|i| entry(&format!("dir/{}/new.txt", i * 2), Change::Added))
            .collect();
        patch_status_entries(&mut big, &big_scopes, big_fresh);
        assert_eq!(big.len(), 350);
    }

    #[test]
    fn a_watched_open_keeps_its_status_for_the_first_read() {
        let repo = crate::testing::TestRepo::init();
        repo.write("a.txt", "1\n").commit_all("init");
        let session = Session::default();
        let clean = session.open_watched(repo.path(), |_| {}).unwrap();
        assert_eq!(clean.rows, 1);
        session.close(clean.id).unwrap();

        repo.write("a.txt", "2\n").write("new.txt", "n\n");
        let dirty = session.open_watched(repo.path(), |_| {}).unwrap();
        assert_eq!(dirty.rows, 2, "with the working-copy row");
        let open = session.get(dirty.id).unwrap();
        let kept = lock(&open.slot.status).clone().unwrap().status;
        assert_eq!(kept, open.repo.status().unwrap());
        assert_eq!(kept, session.repo_status(dirty.id).unwrap());
    }

    #[test]
    fn a_stat_refresh_tells_its_own_index_write_from_staging_or_commits_elsewhere() {
        let repo = crate::testing::TestRepo::init();
        repo.write("a.txt", "1\n").commit_all("init");
        let opened = crate::repo::open(repo.path()).unwrap();
        let key = status_key(&opened);
        let staged = staged_entries(&opened);
        let moved = || moved_meanwhile(&opened, staged.as_ref(), &key);

        repo.write("a.txt", "1\n");
        repo.git(&["update-index", "-q", "--refresh"]);
        assert!(!moved(), "stat data only");

        repo.write("b.txt", "b\n");
        repo.git(&["add", "b.txt"]);
        assert!(moved(), "staged elsewhere");
        repo.git(&["commit", "-q", "-m", "b"]);
        assert!(moved(), "committed elsewhere");
    }

    #[test]
    fn counting_changes_leaves_the_index_to_status_reads() {
        let repo = crate::testing::TestRepo::init();
        repo.write("a.txt", "1\n").commit_all("init");
        let session = Session::default();
        let id = session.open_watched(repo.path(), |_| {}).unwrap().id;
        let index = repo.path().join(".git/index");
        let stamp = || std::fs::metadata(&index).unwrap().modified().unwrap();
        // Past the opening's own stat refresh, and past the index's racy second.
        std::thread::sleep(std::time::Duration::from_millis(1100));
        let before = stamp();
        repo.write("a.txt", "1\n");

        assert_eq!(session.change_count(id).unwrap(), 0);
        std::thread::sleep(std::time::Duration::from_millis(500));
        assert_eq!(stamp(), before, "a count runs no update-index");

        session.repo_status(id).unwrap();
        let deadline = Instant::now() + std::time::Duration::from_secs(5);
        while stamp() == before && Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert_ne!(stamp(), before, "a status read refreshes the stale stats");
    }

    #[test]
    fn a_write_that_touches_no_file_keeps_the_status_unless_its_rules_moved() {
        let repo = crate::testing::TestRepo::init();
        repo.write("a.txt", "1\n").commit_all("init");
        repo.write("a.txt", "2\n").git(&["stash"]);
        repo.write("new.txt", "n\n");
        let session = Session::default();
        let id = session.open_watched(repo.path(), |_| {}).unwrap().id;
        let slot = session.get(id).unwrap().slot;
        assert_eq!(session.repo_status(id).unwrap().entries.len(), 1);

        let stash = repo.git(&["rev-parse", "stash@{0}"]).trim().to_owned();
        let kept = |what: &str| assert!(lock(&slot.status).is_some(), "{what} moves no file");
        session.create_branch(id, "side", None, false).unwrap();
        kept("a new branch");
        session.rename_branch(id, "side", "other").unwrap();
        kept("a renamed branch");
        session.delete_branch(id, "other", false).unwrap();
        kept("a deleted branch");
        session.stash_drop(id, &stash).unwrap();
        kept("a dropped stash");

        session
            .exclusive_no_files(id, "Ignore new files", |open, _| {
                let exclude = open.repo.gix().common_dir().join("info/exclude");
                std::fs::create_dir_all(exclude.parent().unwrap()).unwrap();
                std::fs::write(exclude, "new.txt\n").unwrap();
                Ok(())
            })
            .unwrap();
        assert!(
            lock(&slot.status).is_none(),
            "info/exclude changes what status shows"
        );
        assert!(session.repo_status(id).unwrap().entries.is_empty());
    }

    #[test]
    fn setup_and_ignore_writes_invalidate_cached_status() {
        let repo = crate::testing::TestRepo::init();
        repo.write("a.txt", "1\n").commit_all("init");
        let session = Session::default();
        let id = session.open_watched(repo.path(), |_| {}).unwrap().id;
        let slot = session.get(id).unwrap().slot;

        assert!(session.repo_status(id).unwrap().entries.is_empty());
        session
            .ignore(id, "gen.tmp", crate::ignore::IgnoreScope::File)
            .unwrap();
        assert!(
            session
                .repo_status(id)
                .unwrap()
                .entries
                .iter()
                .any(|e| e.path == ".gitignore")
        );

        session
            .agent_setup(id, crate::agent_setup::AgentTarget::Generic, false)
            .unwrap();
        assert!(
            session
                .repo_status(id)
                .unwrap()
                .entries
                .iter()
                .any(|e| e.path == "GITGUD_AGENT.md")
        );

        let _ = session.unity_apply_repo_setup(id, true, true).unwrap();
        assert!(
            lock(&slot.status).is_none(),
            "unity_apply_repo_setup must drop cached status"
        );
    }

    #[test]
    fn stat_refresh_keeps_stale_stats_when_index_is_locked() {
        let repo = crate::testing::TestRepo::init();
        repo.write("a.txt", "1\n").commit_all("init");
        let session = Session::default();
        let id = session.open_watched(repo.path(), |_| {}).unwrap().id;
        let open = session.get(id).unwrap();
        let wait_for_refresh = || {
            let deadline = Instant::now() + Duration::from_secs(5);
            while !lock(&session.index_stat_refreshes).is_empty() {
                assert!(Instant::now() < deadline, "the refresh never ends");
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        // Opening may have started one of its own.
        wait_for_refresh();
        let _paused = open.slot.watch(RepoWatcher::pause);
        // Git only needs the lock when an entry's times are out of date, as this leaves them.
        let blob = repo.git(&["rev-parse", "HEAD:a.txt"]);
        let entry = format!("100644,{},a.txt", blob.trim());
        repo.git(&["update-index", "--cacheinfo", &entry]);
        let dirty = open.slot.watch(RepoWatcher::dirty).unwrap();
        let epoch = lock(&dirty).epoch();
        let key = status_key(&open.repo);
        *lock(&open.slot.status) = Some(CachedStatus {
            status: open.repo.status().unwrap(),
            epoch,
            key: key.clone(),
            stale_stats: true,
        });
        let index_lock = open.repo.gix().git_dir().join("index.lock");
        std::fs::write(&index_lock, b"busy").unwrap();
        session.maybe_refresh_index_stats(&open, dirty, epoch, key);
        wait_for_refresh();
        let _ = std::fs::remove_file(&index_lock);
        assert!(
            lock(&open.slot.status).as_ref().unwrap().stale_stats,
            "exit 128 from index.lock must not clear stale_stats"
        );
    }

    #[test]
    fn watched_read_status_and_exclusive_paths_patch_incrementally() {
        let session = Session::default();
        let repo = crate::testing::TestRepo::init();
        repo.write("a.txt", "1\n");
        repo.write("sub/b.txt", "2\n");
        repo.commit_all("init");

        let opened = session.open_watched(repo.path(), |_| {}).unwrap();
        let slot = session.get(opened.id).unwrap().slot;
        let dirty = slot.watch(RepoWatcher::dirty).unwrap();

        // Writes a file, then waits for its watch events to arrive and settle.
        let edit = |path: &str, text: &str| {
            let before = lock(&dirty).epoch();
            repo.write(path, text);
            let mut seen = before;
            loop {
                std::thread::sleep(Duration::from_millis(100));
                let now = lock(&dirty).epoch();
                if now != before && now == seen {
                    return now;
                }
                seen = now;
            }
        };

        // Seed cache on clean tree.
        assert!(session.repo_status(opened.id).unwrap().entries.is_empty());

        let edited = edit("sub/b.txt", "changed\n");
        let s1 = session.repo_status(opened.id).unwrap();
        assert_eq!(s1.entries.len(), 1);
        assert_eq!(s1.entries[0].path, "sub/b.txt");
        let cached_epoch = lock(&slot.status).as_ref().unwrap().epoch;
        assert_eq!(cached_epoch, edited);

        edit("sub/b.txt", "2\n");
        assert!(session.repo_status(opened.id).unwrap().entries.is_empty());

        edit("a.txt", "edited\n");
        let s2 = session.repo_status(opened.id).unwrap();
        assert_eq!(s2.entries.len(), 1);

        session.stage(opened.id, &["a.txt".into()]).unwrap();
        let after_stage = session.repo_status(opened.id).unwrap();
        assert!(after_stage.entries[0].index.is_some());

        session.unstage(opened.id, &["a.txt".into()]).unwrap();
        let after_unstage = session.repo_status(opened.id).unwrap();
        assert!(after_unstage.entries[0].index.is_none());
        assert!(after_unstage.entries[0].worktree.is_some());

        session.discard(opened.id, &["a.txt".into()]).unwrap();
        assert!(session.repo_status(opened.id).unwrap().entries.is_empty());
    }
}
