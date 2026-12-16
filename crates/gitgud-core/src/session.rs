use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, RwLock, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rayon::prelude::*;
use serde::Serialize;

use crate::ai::{self, AiProviderStatus};
use crate::blame::{BlameLine, FileCommit};
use crate::branches::CheckoutOption;
use crate::change_stats::FileStat;
use crate::cli::GitCli;
use crate::compare::{self, Comparison, Mode as CompareMode, Point};
use crate::config;
use crate::diff::FileDiff;
use crate::git;
use crate::graph::{Graph, GraphOrder, Row};
use crate::history::{Action, HistoryPlan, PlanPrediction, Step};
use crate::ignore::{GITIGNORE, IgnoreScope};
use crate::jobs::{self, JobId, JobKind, JobRun, JobSpec, JobState, Jobs};
use crate::lfs::{self, LfsCacheStats, LfsInfo, LfsLock};
use crate::merge::{MergeOutcome, MergeState, Side};
use crate::oplog::{
    OpEntry, OpLog, OpLogStats, ReflogEntry, label_amend, label_commit, label_paths,
};
use crate::ops::{CommitOptions, ResetMode};
use crate::overlap::{self, Overlap};
use crate::partial_lfs::{self, FollowCheck, Followed, LfsPlan, PartialState};
use crate::proposals::{self, ProposalSummary, WorktreeInfo};
use crate::rebase::{RebaseOutcome, RebaseState, RebaseStep};
use crate::remote::{PullOutcome, PullStrategy};
use crate::repo::{self, Error, Repo};
use crate::repo_state::RepoState;
use crate::scene_watch::UnityScenesWatcher;
use crate::sequencer::{SequencerKind, SequencerState, SequencerStep};
use crate::stacks::BranchStack;
use crate::tags::TagInfo;
use crate::task::{Cancel, Progress};
use crate::unity::{self, MetaIssue, UnityInfo};
use crate::unity_merge::{self, MergeCheck, MergeOffer, PropertyMerge, RowPick};
use crate::unity_yaml::{self, UnityIntegrityIssue, UnityRepoSetupStatus, UnityYamlDiff};
use crate::watch::{self, PausedRefs, RepoWatcher, WatchDelta, WatchDirty};
use crate::worktree::LineSelect;

/// Local operation timing sample for diagnostics (no external telemetry).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TimingSample {
    pub op: String,
    pub elapsed_ms: u64,
    pub at: i64,
}

const MAX_TIMING_SAMPLES: usize = 50;
const AUTO_MAINTAIN_EVERY: Duration = Duration::from_secs(30 * 60);
const AUTO_MAINTAIN_MIN_COMMITS: usize = 500;

#[derive(Clone, Copy, PartialEq, Eq)]
enum RefreshKind {
    Full,
    RefsOnly,
}

type FetchLocks = Mutex<HashMap<(u32, String), Arc<Mutex<()>>>>;

/// The repositories the app has open, by id, and the git CLI it writes with.
#[derive(Default)]
pub struct Session {
    next_id: AtomicU32,
    open: Mutex<HashMap<u32, OpenRepo>>,
    watchers: Mutex<HashMap<u32, RepoWatcher>>,
    scene_watchers: Mutex<HashMap<u32, UnityScenesWatcher>>,
    /// The running network task of each repo root, so it can be cancelled, and
    /// the network jobs waiting for their repo or a slot.
    tasks: Mutex<Tasks>,
    tasks_cv: Condvar,
    /// Every job gitgud runs: network, writes, background work.
    jobs: Jobs,
    /// The LFS downloads plan being worked out for each repo; a newer one cancels it.
    lfs_plans: Mutex<HashMap<u32, Cancel>>,
    /// Cancels background texture warming when newer warming starts or the repo closes.
    warm_cancels: Mutex<HashMap<u32, Arc<AtomicBool>>>,
    /// Repo roots currently being fetched by `fetch_paths`, preventing duplicate concurrent fetches.
    active_fetches: Mutex<HashSet<PathBuf>>,
    /// The last follow check of each repo, by [`partial_lfs::follow_key`].
    lfs_follow: Mutex<HashMap<u32, (String, FollowCheck)>>,
    /// The graph of each repo with its history plan drawn in.
    previews: Mutex<HashMap<u32, Arc<Graph>>>,
    /// The last history plan's prediction of each repo; a newer one cancels it.
    predictions: Mutex<HashMap<u32, Cancel>>,
    /// Last silent background refresh timestamp per repo id.
    last_bg_refresh: Mutex<HashMap<u32, Instant>>,
    /// Per-(repo_id, oid) locks so concurrent image requests never race on the same LFS fetch.
    lfs_fetches: FetchLocks,
    /// Recent local operation timings (oldest evicted past 50).
    timings: Mutex<VecDeque<TimingSample>>,
    git: RwLock<Option<Arc<GitCli>>>,
    /// Row order of every graph; a refresh rebuilds graphs drawn in another.
    graph_order: Mutex<GraphOrder>,
    /// Repo folders whose commit-graph is being written, and whether history moved
    /// meanwhile (one more write when it's done).
    commit_graph_writes: Arc<Mutex<HashMap<PathBuf, bool>>>,
    /// Last background `git maintenance run --auto` start per repo root.
    last_auto_maintain: Mutex<HashMap<PathBuf, Instant>>,
    /// Repo roots with a background `git update-index -q --refresh` in flight.
    index_stat_refreshes: Arc<Mutex<HashSet<PathBuf>>>,
}

/// A history plan's prediction and the size of its graph preview.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanPreview {
    pub prediction: PlanPrediction,
    /// Rows of the preview graph.
    pub rows: usize,
}

/// A repository with its graph. Cheap to clone; a refresh swaps in a new graph
/// while readers keep the old one.
#[derive(Clone)]
pub struct OpenRepo {
    pub repo: Arc<Repo>,
    pub graph: Arc<Graph>,
    pub graph_version: u32,
    config_stamp: Option<(std::time::SystemTime, u64)>,
    config_hash: Option<u64>,
    root_key: PathBuf,
    live_repo: Arc<Mutex<Weak<Repo>>>,
    locks: RepoLocks,
    status_cache: Arc<Mutex<Option<CachedStatus>>>,
}

#[derive(Clone)]
struct CachedStatus {
    epoch: u64,
    head: Option<gix::ObjectId>,
    head_name: Option<String>,
    index_stamp: Option<(std::time::SystemTime, u64)>,
    status: crate::repo::Status,
}

/// Locks for one repository on disk, shared by every id it is open under (a
/// reloaded window opens its repos again).
#[derive(Clone, Default)]
struct RepoLocks {
    /// One write at a time: the op log records before and after states.
    writing: Arc<Mutex<()>>,
    /// One refresh at a time, so a slower one can't put back an older graph.
    refreshing: Arc<Mutex<()>>,
}

/// Network jobs the user started that run at once, across repos; the rest queue.
pub const PARALLEL_NETWORK: usize = 3;

#[derive(Default)]
struct Tasks {
    running: HashMap<PathBuf, Task>,
    /// Queued network jobs, oldest first.
    queue: Vec<Waiter>,
}

/// A running network task: the background fetch gives way to one the user started.
#[derive(Clone)]
struct Task {
    cancel: Cancel,
    background: bool,
    /// Counts against [`PARALLEL_NETWORK`].
    counted: bool,
    /// The job it runs, with its title.
    job: Option<(JobId, String)>,
}

struct Waiter {
    key: PathBuf,
    job: JobId,
    title: String,
    /// The job ahead of it on the same repo: when that one fails or is
    /// cancelled, this one is skipped.
    after: Option<(JobId, String)>,
}

/// How a network task gets its repo.
enum Slot<'a> {
    /// Gives way to the user's tasks; refused when anything runs or waits.
    Background,
    /// Refused when anything but a background task runs or waits.
    Now,
    /// Waits its turn as `job`.
    Queue(&'a JobRun),
}

impl Tasks {
    /// Why waiter `at` can't run yet, or `None` when it can.
    fn holds(&self, at: usize) -> Option<String> {
        let me = &self.queue[at];
        if let Some(ahead) = self.queue[..at].iter().find(|w| w.key == me.key) {
            return Some(format!("after {}", ahead.title));
        }
        if let Some(task) = self.running.get(&me.key)
            && !task.background
        {
            return Some(match &task.job {
                Some((_, title)) => format!("after {title}"),
                None => "after another remote operation".to_owned(),
            });
        }
        let busy = self.running.values().filter(|t| t.counted).count();
        let ready_ahead = (0..at)
            .filter(|&i| {
                let w = &self.queue[i];
                !self.queue[..i].iter().any(|v| v.key == w.key)
                    && self.running.get(&w.key).is_none_or(|t| t.background)
            })
            .count();
        (busy + ready_ahead >= PARALLEL_NETWORK).then(|| "waiting for a slot".to_owned())
    }
}

/// Removes a task from [`Session::tasks`] when it ends, panicking or not.
struct TaskSlot<'a> {
    tasks: &'a Mutex<Tasks>,
    tasks_cv: &'a Condvar,
    key: PathBuf,
}

impl Drop for TaskSlot<'_> {
    fn drop(&mut self) {
        lock(self.tasks).running.remove(&self.key);
        self.tasks_cv.notify_all();
    }
}

struct CommitGraphGuard {
    writes: Arc<Mutex<HashMap<PathBuf, bool>>>,
    key: PathBuf,
    armed: bool,
}

impl Drop for CommitGraphGuard {
    fn drop(&mut self) {
        if self.armed {
            lock(&self.writes).remove(&self.key);
        }
    }
}

fn path_key(path: &Path) -> PathBuf {
    let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    #[cfg(windows)]
    {
        let s = resolved.to_string_lossy();
        let trimmed = s.strip_prefix(r"\\?\").unwrap_or(&s);
        PathBuf::from(trimmed.to_ascii_lowercase())
    }
    #[cfg(not(windows))]
    {
        resolved
    }
}

fn short_ref(s: &str) -> String {
    s.chars().take(7).collect()
}

/// `mutex`, also after a panic elsewhere poisoned it: what it guards is only
/// "one at a time", which a panic doesn't break.
fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn config_stamp(repo: &Repo) -> Option<(std::time::SystemTime, u64)> {
    let meta = std::fs::metadata(repo.gix().common_dir().join("config")).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

fn index_stamp(repo: &Repo) -> Option<(std::time::SystemTime, u64)> {
    let meta = std::fs::metadata(repo.gix().index_path()).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

#[derive(PartialEq)]
struct StatusKey {
    head: Option<gix::ObjectId>,
    head_name: Option<String>,
    index_stamp: Option<(std::time::SystemTime, u64)>,
}

fn status_key(repo: &Repo) -> StatusKey {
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
        index_stamp: index_stamp(repo),
    }
}

/// A full status, with what tells whether it still holds.
struct StatusScan {
    epoch: u64,
    before: StatusKey,
    after: StatusKey,
    status: crate::repo::Status,
    stale_stats: bool,
}

impl StatusScan {
    fn read(repo: &Repo, dirty: &Mutex<WatchDirty>) -> Result<Self, Error> {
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

fn path_matches_scope(entry_path: &str, scope: &str) -> bool {
    if cfg!(windows) {
        if entry_path.is_ascii() && scope.is_ascii() {
            return entry_path.eq_ignore_ascii_case(scope)
                || (entry_path.len() > scope.len()
                    && entry_path.as_bytes()[scope.len()] == b'/'
                    && entry_path[..scope.len()].eq_ignore_ascii_case(scope));
        }
        let e = entry_path.to_lowercase();
        let s = scope.to_lowercase();
        return e == s || e.strip_prefix(&s).is_some_and(|rest| rest.starts_with('/'));
    }
    entry_path == scope
        || entry_path
            .strip_prefix(scope)
            .is_some_and(|rest| rest.starts_with('/'))
}

fn patch_status_entries(
    entries: &mut Vec<crate::repo::Entry>,
    scopes: &[String],
    fresh: Vec<crate::repo::Entry>,
) {
    entries.retain(|e| {
        !scopes.iter().any(|s| path_matches_scope(&e.path, s))
            && !fresh.iter().any(|f| f.path == e.path)
    });
    entries.extend(fresh);
    entries.sort_by(|a, b| a.path.cmp(&b.path));
}

struct InvalidateOnDrop<'a> {
    cache: &'a Mutex<Option<CachedStatus>>,
    dirty: Option<Arc<Mutex<WatchDirty>>>,
    armed: bool,
}

impl<'a> InvalidateOnDrop<'a> {
    fn new(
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

    fn disarm(&mut self) {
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

/// Adds the files edited since `epoch` to `paths` and returns the epoch that covers
/// them; `None` when only a full scan can tell.
fn add_edits_since(paths: &mut Vec<String>, dirty: &Mutex<WatchDirty>, epoch: u64) -> Option<u64> {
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

/// The outcome of an undo or redo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Reverted {
    pub opened: Opened,
    /// The action that was undone or redone.
    pub action: String,
}

/// The outcome of a pull operation alongside the refreshed repo state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PullResult {
    pub opened: Opened,
    pub outcome: PullOutcome,
    /// What a partial repo downloaded for its scenes, or left waiting (no plan).
    pub lfs: Option<partial_lfs::Followed>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Opened {
    pub id: u32,
    pub root: PathBuf,
    /// Graph rows, the working-copy row included.
    pub rows: usize,
    /// Bumped each time the graph is rebuilt, so views know to refetch rows.
    pub graph_version: u32,
    pub graph_order: GraphOrder,
}

impl Session {
    /// Opens the repository containing `path`, walks its history and lays out its
    /// graph. A working-copy row is added when there are uncommitted changes.
    ///
    /// # Errors
    /// See [`repo::open`], [`Repo::status`] and [`Graph::build`].
    pub fn open(&self, path: impl AsRef<Path>) -> Result<Opened, Error> {
        self.open_with(path.as_ref(), None)
    }

    /// As [`Session::open`], then calls `on_change` with the repo's id after outside changes to
    /// the work tree or refs, debounced. Changes made through [`Session::write`] are not reported.
    ///
    /// # Errors
    /// As [`Session::open`], and [`Error::Read`] when the watch can't be set up.
    pub fn open_watched(
        &self,
        path: impl AsRef<Path>,
        on_change: impl Fn(u32) + Send + 'static,
    ) -> Result<Opened, Error> {
        self.open_with(path.as_ref(), Some(Box::new(on_change)))
    }

    fn open_with(
        &self,
        path: &Path,
        on_change: Option<Box<dyn Fn(u32) + Send>>,
    ) -> Result<Opened, Error> {
        let started = Instant::now();
        let repo = self.reuse_or_open(path)?;
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let root_key = path_key(repo.root());
        let (locks, live_repo) = self
            .lock()
            .values()
            .find(|o| o.root_key == root_key)
            .map(|o| (o.locks.clone(), o.live_repo.clone()))
            .unwrap_or_default();
        let live = live_repo.clone();
        // The files and the history are read side by side; watching starts first, so an edit
        // made meanwhile isn't missed.
        let scan = || -> Result<_, Error> {
            let Some(on_change) = on_change else {
                return Ok((repo.is_dirty()?, None));
            };
            let watcher = RepoWatcher::start(repo.clone(), move || {
                if let Some(current) = lock(&live).upgrade() {
                    unity_yaml::forget_guid_index(&current);
                }
                on_change(id);
            })?;
            let scan = StatusScan::read(&repo, &watcher.dirty())?;
            Ok((!scan.status.entries.is_empty(), Some((watcher, scan))))
        };
        let mut watched = None;
        let graph = std::thread::scope(|s| {
            let scan = s.spawn(scan);
            Graph::build_when(&repo, self.graph_order(), || {
                let (dirty, found) = scan
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic))?;
                watched = found;
                Ok(dirty)
            })
        })?;
        *lock(&live_repo) = Arc::downgrade(&repo);
        let open = OpenRepo {
            config_stamp: config_stamp(&repo),
            config_hash: config::config_meaningful_hash(&repo),
            repo,
            graph: Arc::new(graph),
            graph_version: 0,
            root_key,
            live_repo,
            locks,
            status_cache: Arc::new(Mutex::new(None)),
        };
        let opened = opened(id, &open);
        warm_guid_index(&self.jobs, &open.repo);
        prune_disk_cache(&self.jobs, &open.repo);
        self.keep_commit_graph(&open);
        self.lock().insert(id, open.clone());
        if let Some((watcher, scan)) = watched {
            let dirty = watcher.dirty();
            if lock(&dirty).epoch() != scan.epoch {
                watcher.report();
            }
            self.watchers().insert(id, watcher);
            self.keep_status(id, &open, dirty, scan);
        }
        self.record_timing("open", started);
        Ok(opened)
    }

    /// The repository at `path`; one already open (a reloaded window opens its
    /// repos again) is shared with its caches, unless its config changed since.
    fn reuse_or_open(&self, path: impl AsRef<Path>) -> Result<Arc<Repo>, Error> {
        let (repo, reused) = self.lookup_open_or_fresh(path, true)?;
        if reused {
            unity_yaml::forget_guid_index(&repo);
        }
        Ok(repo)
    }

    fn lookup_open_or_fresh(
        &self,
        path: impl AsRef<Path>,
        match_config: bool,
    ) -> Result<(Arc<Repo>, bool), Error> {
        let fresh = repo::open(path)?;
        let root_key = path_key(fresh.root());
        let stamp = match_config.then(|| config_stamp(&fresh));
        let same = self
            .lock()
            .values()
            .find(|o| o.root_key == root_key && (!match_config || Some(o.config_stamp) == stamp))
            .map(|o| o.repo.clone());
        Ok(match same {
            Some(repo) => (repo, true),
            None => (Arc::new(fresh), false),
        })
    }

    /// Reads working-copy status of repo `id` and records a local latency sample.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Read`].
    pub fn repo_status(&self, id: u32) -> Result<crate::repo::Status, Error> {
        let started = Instant::now();
        let open = self.get(id)?;
        let status = self.read_status_cached(id, &open, &open.repo, false)?;
        self.record_timing("status", started);
        Ok(status)
    }

    fn read_status_cached(
        &self,
        id: u32,
        open: &OpenRepo,
        repo: &Repo,
        force_full: bool,
    ) -> Result<crate::repo::Status, Error> {
        let Some(dirty_arc) = self.watchers().get(&id).map(RepoWatcher::dirty) else {
            // Standalone / unwatched repos never serve cached status so direct disk edits in tests stay visible.
            return repo.status();
        };
        let epoch_before = lock(&dirty_arc).epoch();
        let key = status_key(repo);
        let cached_snapshot = if force_full {
            None
        } else {
            lock(&open.status_cache)
                .as_ref()
                .filter(|c| {
                    c.head == key.head
                        && c.head_name == key.head_name
                        && c.index_stamp == key.index_stamp
                })
                .cloned()
        };
        if let Some(cached) = cached_snapshot {
            let delta = lock(&dirty_arc).changes_since(cached.epoch);
            match delta {
                WatchDelta::Unchanged => return Ok(cached.status),
                WatchDelta::Paths(paths) => {
                    let mut patched = cached.status;
                    let (fresh, has_stale_stats) = repo.status_entries_of_checked(&paths)?;
                    patch_status_entries(&mut patched.entries, &paths, fresh);
                    if lock(&dirty_arc).epoch() == epoch_before {
                        let key_after = status_key(repo);
                        if key_after.head == key.head
                            && key_after.head_name == key.head_name
                            && key_after.index_stamp == key.index_stamp
                        {
                            *lock(&open.status_cache) = Some(CachedStatus {
                                epoch: epoch_before,
                                head: key.head,
                                head_name: key.head_name.clone(),
                                index_stamp: key_after.index_stamp,
                                status: patched.clone(),
                            });
                            lock(&dirty_arc).prune_through(epoch_before);
                            if has_stale_stats {
                                self.maybe_refresh_index_stats(
                                    id,
                                    open,
                                    dirty_arc,
                                    epoch_before,
                                    key.head,
                                    key.head_name,
                                );
                            }
                        }
                    }
                    return Ok(patched);
                }
                WatchDelta::FullRescan => {}
            }
        }
        let scan = StatusScan::read(repo, &dirty_arc)?;
        let status = scan.status.clone();
        self.keep_status(id, open, dirty_arc, scan);
        Ok(status)
    }

    /// Caches `scan` unless something moved since it began.
    fn keep_status(
        &self,
        id: u32,
        open: &OpenRepo,
        dirty: Arc<Mutex<WatchDirty>>,
        scan: StatusScan,
    ) {
        let StatusScan {
            epoch,
            before,
            after,
            status,
            stale_stats,
        } = scan;
        if lock(&dirty).epoch() != epoch
            || after.head != before.head
            || after.head_name != before.head_name
        {
            return;
        }
        *lock(&open.status_cache) = Some(CachedStatus {
            epoch,
            head: after.head,
            head_name: after.head_name.clone(),
            index_stamp: after.index_stamp,
            status,
        });
        lock(&dirty).prune_through(epoch);
        if stale_stats {
            self.maybe_refresh_index_stats(id, open, dirty, epoch, after.head, after.head_name);
        }
    }

    fn maybe_refresh_index_stats(
        &self,
        id: u32,
        open: &OpenRepo,
        dirty: Arc<Mutex<WatchDirty>>,
        expected_epoch: u64,
        expected_head: Option<gix::ObjectId>,
        expected_head_name: Option<String>,
    ) {
        let Ok(git) = self.git() else {
            return;
        };
        {
            let mut active = lock(&self.index_stat_refreshes);
            if !active.insert(open.root_key.clone()) {
                return;
            }
        }
        let guard = StatRefreshSlotGuard {
            active: self.index_stat_refreshes.clone(),
            key: open.root_key.clone(),
        };
        let refs_paused = self.pause_refs(id);
        let locks = open.locks.clone();
        let repo = open.repo.clone();
        let status_cache = open.status_cache.clone();
        let jobs = self.jobs.clone();
        std::thread::spawn(move || {
            let _slot = guard;
            let _refs_paused = refs_paused;
            let Ok(_one_writer) = locks.writing.try_lock() else {
                return;
            };
            if lock(&dirty).epoch() != expected_epoch {
                return;
            }
            let key_now = status_key(&repo);
            if key_now.head != expected_head || key_now.head_name != expected_head_name {
                return;
            }
            let job = jobs.start(
                JobSpec::new(JobKind::Maintenance, "Refresh index stats")
                    .root(repo.root())
                    .background()
                    .uncancellable(),
            );
            let res = {
                let _current = jobs::enter(job.handle());
                git.run_status(repo.root(), &["update-index", "-q", "--refresh"], None)
            };
            job.finish(&res);
            if lock(&dirty).epoch() == expected_epoch {
                let mut cache = lock(&status_cache);
                if let Some(cached) = cache.as_mut()
                    && cached.epoch == expected_epoch
                    && cached.head == expected_head
                    && cached.head_name == expected_head_name
                {
                    cached.index_stamp = index_stamp(&repo);
                }
            }
        });
    }

    /// Status, any stopped merge / rebase / cherry-pick, and the Undo / Redo labels of repo
    /// `id`: what the repo view reads after every write or outside change, in one call.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Read`].
    pub fn repo_state(&self, id: u32) -> Result<RepoState, Error> {
        let open = self.get(id)?;
        let (undo, redo) = OpLog::for_repo(&open.repo).undo_redo_labels()?;
        Ok(RepoState {
            status: self.repo_status(id)?,
            merge: self.merge_state(id)?,
            rebase: self.rebase_state(id)?,
            sequencer: self.sequencer_state(id)?,
            undo,
            redo,
        })
    }

    /// Reads a slice of commit graph rows for repo `id` and records a local latency sample.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Read`].
    pub fn graph_rows(&self, id: u32, start: usize, count: usize) -> Result<Vec<Row>, Error> {
        let started = Instant::now();
        let open = self.get(id)?;
        let rows = open.graph.rows(&open.repo, start, count)?;
        self.record_timing("graph_rows", started);
        Ok(rows)
    }

    pub fn graph_order(&self) -> GraphOrder {
        *lock(&self.graph_order)
    }

    /// Sets the row order of every graph, re-sorting each open one in memory (a new
    /// `graph_version`), and returns the ids of open repos that changed.
    pub fn set_graph_order(&self, order: GraphOrder) -> Vec<u32> {
        *lock(&self.graph_order) = order;
        let ids: Vec<u32> = self.lock().keys().copied().collect();
        let mut changed = Vec::new();
        for &id in &ids {
            let Ok(locks) = self.get(id).map(|o| o.locks) else {
                continue;
            };
            // A refresh under way finishes first; one started after reads the new order.
            let _one_refresh = lock(&locks.refreshing);
            let Ok(open) = self.get(id) else {
                continue;
            };
            if open.graph.order() == order {
                continue;
            }
            let updated = OpenRepo {
                graph: Arc::new(open.graph.reorder(order)),
                graph_version: open.graph_version + 1,
                ..open
            };
            // Closed meanwhile: nothing to show it.
            if self.replace(id, updated).is_ok() {
                changed.push(id);
            }
        }
        changed
    }

    /// Re-reads a repository after something changed it. The graph is rebuilt only
    /// when a ref or HEAD moved, the working copy turned clean or dirty, or the
    /// graph order changed.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or a read error.
    pub fn refresh(&self, id: u32) -> Result<Opened, Error> {
        self.refresh_inner(id, RefreshKind::Full, false)
    }

    /// Re-reads refs and commit graph of repo `id` without scanning the work tree.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or a read error.
    pub fn refresh_refs(&self, id: u32) -> Result<Opened, Error> {
        self.refresh_inner(id, RefreshKind::RefsOnly, false)
    }

    fn refresh_inner(
        &self,
        id: u32,
        kind: RefreshKind,
        force_reload: bool,
    ) -> Result<Opened, Error> {
        let started = Instant::now();
        if kind == RefreshKind::Full
            && let Some(watcher) = self.watchers().get(&id)
        {
            watcher.catch_up();
        }
        let locks = self.get(id)?.locks;
        let _one_refresh = lock(&locks.refreshing);
        // Read after the lock: a refresh that just finished may have swapped it.
        let open = self.get(id)?;
        if kind == RefreshKind::Full {
            open.repo.invalidate_index_cache();
            unity_yaml::forget_guid_index(&open.repo);
        }
        let stamp = config_stamp(&open.repo);
        let stamp_changed = stamp != open.config_stamp;
        let new_hash = if force_reload || stamp_changed {
            config::config_meaningful_hash(&open.repo)
        } else {
            open.config_hash
        };
        let reload =
            force_reload || (stamp_changed && (new_hash.is_none() || new_hash != open.config_hash));
        let repo = if reload {
            let fresh_repo = repo::open(open.repo.root())?;
            fresh_repo.carry_over_from(&open.repo);
            let arc = Arc::new(fresh_repo);
            *lock(&open.live_repo) = Arc::downgrade(&arc);
            arc
        } else {
            open.repo.clone()
        };
        let dirty = match kind {
            RefreshKind::Full => {
                if self.watchers().contains_key(&id) {
                    !self
                        .read_status_cached(id, &open, &repo, false)?
                        .entries
                        .is_empty()
                } else {
                    repo.is_dirty()?
                }
            }
            RefreshKind::RefsOnly => open.graph.asked_wip(),
        };
        let order = self.graph_order();
        let Some(fresh_graph) = open.graph.refresh(&repo, dirty, order)? else {
            if reload || stamp_changed {
                let updated = OpenRepo {
                    repo,
                    graph: open.graph.clone(),
                    graph_version: open.graph_version,
                    config_stamp: stamp,
                    config_hash: new_hash,
                    root_key: open.root_key.clone(),
                    live_repo: open.live_repo.clone(),
                    locks: open.locks.clone(),
                    status_cache: open.status_cache.clone(),
                };
                return self.replace(id, updated);
            }
            return Ok(opened(id, &open));
        };
        let (final_stamp, final_hash) = if reload {
            (config_stamp(&repo), config::config_meaningful_hash(&repo))
        } else {
            (stamp, new_hash)
        };
        let fresh = OpenRepo {
            config_stamp: final_stamp,
            config_hash: final_hash,
            repo,
            graph: Arc::new(fresh_graph),
            graph_version: open.graph_version + 1,
            root_key: open.root_key.clone(),
            live_repo: open.live_repo.clone(),
            locks: open.locks.clone(),
            status_cache: open.status_cache.clone(),
        };
        if !open.graph.same_refs(&fresh.graph) {
            self.keep_commit_graph(&fresh);
        }
        let opened = self.replace(id, fresh)?;
        self.record_timing(
            match kind {
                RefreshKind::Full => "refresh",
                RefreshKind::RefsOnly => "refresh_refs",
            },
            started,
        );
        Ok(opened)
    }

    fn maybe_auto_maintain(&self, open: &OpenRepo) {
        if open.graph.len() < AUTO_MAINTAIN_MIN_COMMITS {
            return;
        }
        {
            let mut last = lock(&self.last_auto_maintain);
            if let Some(prev) = last.get(&open.root_key)
                && prev.elapsed() < AUTO_MAINTAIN_EVERY
            {
                return;
            }
            last.insert(open.root_key.clone(), Instant::now());
        }
        let Ok(git) = self.git() else {
            return;
        };
        let repo = open.repo.clone();
        let jobs = self.jobs.clone();
        std::thread::spawn(move || {
            let job = jobs.start(
                JobSpec::new(JobKind::Maintenance, "git maintenance")
                    .root(repo.root())
                    .background()
                    .uncancellable(),
            );
            let res = {
                let _current = jobs::enter(job.handle());
                git.run_background(repo.root(), &["maintenance", "run", "--auto"])
            };
            if let Err(e) = &res {
                eprintln!(
                    "gitgud: background git maintenance failed for {}: {e}",
                    repo.root().display()
                );
            }
            job.finish(&res);
        });
    }

    /// Brings `repo`'s commit-graph up to date in the background (graph walks are ~10×
    /// faster with one). One write per repo folder at a time.
    fn keep_commit_graph(&self, open: &OpenRepo) {
        if open.graph.is_empty() {
            return;
        }
        let repo = &open.repo;
        let git = match self.git() {
            Ok(git) => git,
            Err(e) => {
                eprintln!("gitgud: no git to write the commit-graph with: {e}");
                return;
            }
        };
        let key = path_key(repo.gix().common_dir());
        {
            let mut writes = lock(&self.commit_graph_writes);
            if let Some(again) = writes.get_mut(&key) {
                *again = true;
                return;
            }
            writes.insert(key.clone(), false);
        }
        let repo = repo.clone();
        let writes = self.commit_graph_writes.clone();
        let jobs = self.jobs.clone();
        std::thread::spawn(move || {
            let mut guard = CommitGraphGuard {
                writes: writes.clone(),
                key: key.clone(),
                armed: true,
            };
            loop {
                let job = jobs.start(
                    JobSpec::new(JobKind::Maintenance, "Update commit-graph")
                        .root(repo.root())
                        .background()
                        .uncancellable(),
                );
                let res = {
                    let _current = jobs::enter(job.handle());
                    repo.update_commit_graph(&git)
                };
                if let Err(e) = &res {
                    eprintln!(
                        "gitgud: cannot write the commit-graph of {}: {e}",
                        repo.root().display()
                    );
                }
                job.finish(&res);
                let mut pending = lock(&writes);
                if pending.get(&key) == Some(&true) {
                    pending.insert(key.clone(), false);
                    continue;
                }
                pending.remove(&key);
                guard.armed = false;
                break;
            }
        });
    }

    /// Puts `updated` in place of repo `id`, unless it was closed meanwhile.
    fn replace(&self, id: u32, updated: OpenRepo) -> Result<Opened, Error> {
        let mut open = self.lock();
        let slot = open.get_mut(&id).ok_or(Error::UnknownRepo(id))?;
        let res = opened(id, &updated);
        *slot = updated;
        Ok(res)
    }

    /// # Errors
    /// [`Error::UnknownRepo`] when `id` was never opened or is closed.
    pub fn get(&self, id: u32) -> Result<OpenRepo, Error> {
        self.lock().get(&id).cloned().ok_or(Error::UnknownRepo(id))
    }

    /// Closes the repository and stops watching it.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] when `id` was never opened or is already closed.
    pub fn close(&self, id: u32) -> Result<(), Error> {
        self.watchers().remove(&id);
        lock(&self.scene_watchers).remove(&id);
        if let Some(prediction) = lock(&self.predictions).remove(&id) {
            prediction.cancel();
        }
        lock(&self.previews).remove(&id);
        lock(&self.last_bg_refresh).remove(&id);
        if let Some(plan) = lock(&self.lfs_plans).remove(&id) {
            plan.cancel();
        }
        if let Some(warm) = lock(&self.warm_cancels).remove(&id) {
            warm.store(true, Ordering::Relaxed);
        }
        lock(&self.lfs_follow).remove(&id);
        lock(&self.lfs_fetches).retain(|(repo_id, _), _| *repo_id != id);
        let removed = {
            let mut open = self.lock();
            let entry = open.remove(&id);
            let should_cancel = entry
                .as_ref()
                .is_some_and(|e| !open.values().any(|o| o.root_key == e.root_key));
            if should_cancel && let Some(e) = &entry {
                let tasks = lock(&self.tasks);
                if let Some(task) = tasks.running.get(&e.root_key) {
                    task.cancel.cancel();
                }
                for waiter in tasks.queue.iter().filter(|w| w.key == e.root_key) {
                    self.jobs.cancel(waiter.job);
                }
            }
            entry
        };
        removed.map(drop).ok_or(Error::UnknownRepo(id))
    }

    /// Calls `on_scenes` when Unity opens a scene in the repo's project. Does
    /// nothing for a repo without a Unity project.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or [`Error::Read`] when the watch can't be set up.
    pub fn watch_unity_scenes(
        &self,
        id: u32,
        on_scenes: impl Fn() + Send + 'static,
    ) -> Result<(), Error> {
        let repo = self.get(id)?.repo;
        if let Some(watcher) = UnityScenesWatcher::start(repo.root(), on_scenes)? {
            lock(&self.scene_watchers).insert(id, watcher);
        }
        Ok(())
    }

    /// Runs a git write on repository `id` with the watcher paused, records it in
    /// the op log as `action` (Ctrl+Z undoes it), then refreshes.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Git`] when git is unusable, or the write's error.
    pub fn write(
        &self,
        id: u32,
        action: &str,
        op: impl FnOnce(&Repo, &GitCli) -> Result<(), Error>,
    ) -> Result<Opened, Error> {
        let started = Instant::now();
        self.exclusive(id, action, |open, git| {
            OpLog::for_repo(&open.repo).record(&open.repo, git, action, || op(&open.repo, git))
        })?;
        self.record_timing(action, started);
        self.refresh(id)
    }

    fn write_paths(
        &self,
        id: u32,
        action: &str,
        paths: &[String],
        op: impl FnOnce(&Repo, &GitCli) -> Result<(), Error>,
    ) -> Result<Opened, Error> {
        let started = Instant::now();
        self.exclusive_paths(id, action, |open, git| {
            OpLog::for_repo(&open.repo).record(&open.repo, git, action, || op(&open.repo, git))?;
            Ok(((), paths.to_vec()))
        })?;
        self.record_timing(action, started);
        self.refresh(id)
    }

    /// As [`Session::write`], for an action that can lose work-tree content in
    /// `paths`: the work tree is snapshotted first, so Ctrl+Z gets it back.
    ///
    /// # Errors
    /// As [`Session::write`], or a snapshot error (then `op` doesn't run).
    pub fn write_destructive(
        &self,
        id: u32,
        action: &str,
        paths: &[String],
        op: impl FnOnce(&Repo, &GitCli) -> Result<(), Error>,
    ) -> Result<Opened, Error> {
        let started = Instant::now();
        self.exclusive_paths(id, action, |open, git| {
            OpLog::for_repo(&open.repo).record_destructive(
                &open.repo,
                git,
                action,
                paths,
                || op(&open.repo, git),
            )?;
            Ok(((), paths.to_vec()))
        })?;
        self.record_timing(action, started);
        self.refresh(id)
    }

    /// As [`Session::write_destructive`], computing `paths` under the write lock
    /// to avoid TOCTOU races with concurrent writes or external edits.
    ///
    /// # Errors
    /// As [`Session::write_destructive`], or `prepare`'s error.
    pub fn write_destructive_with(
        &self,
        id: u32,
        action: &str,
        prepare: impl FnOnce(&Repo, &GitCli) -> Result<Vec<String>, Error>,
        op: impl FnOnce(&Repo, &GitCli) -> Result<(), Error>,
    ) -> Result<Opened, Error> {
        let started = Instant::now();
        self.exclusive(id, action, |open, git| {
            let paths = prepare(&open.repo, git)?;
            OpLog::for_repo(&open.repo)
                .record_destructive(&open.repo, git, action, &paths, || op(&open.repo, git))
        })?;
        self.record_timing(action, started);
        self.refresh(id)
    }

    /// Checks out local branch `name`, snapshotting the files it rewrites so
    /// Ctrl+Z switches back with them as they were.
    ///
    /// # Errors
    /// [`Error::Refused`] for an unknown branch, or git's refusal (local
    /// changes that would be overwritten); then nothing changed.
    pub fn checkout(&self, id: u32, name: &str) -> Result<Opened, Error> {
        let action = format!("Check out {name}");
        self.write_destructive_with(
            id,
            &action,
            |repo, _| repo.checkout_paths(name),
            |repo, git| repo.checkout(git, name),
        )
    }

    /// Merges `branch` into the current branch. Clean merges commit; conflicted
    /// ones stop (see [`Session::merge_state`]). Undoable either way.
    ///
    /// # Errors
    /// [`Error::Refused`] while a merge is in progress, or git's error.
    pub fn merge(&self, id: u32, branch: &str) -> Result<Opened, Error> {
        let action = format!("Merge {branch}");
        self.write_destructive_with(
            id,
            &action,
            |repo, git| repo.merge_paths(git, branch),
            |repo, git| repo.merge(git, branch).map(drop),
        )
    }

    /// The merge in progress in repo `id`, if any.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or a read error.
    pub fn merge_state(&self, id: u32) -> Result<Option<MergeState>, Error> {
        self.get(id)?.repo.merge_state(&*self.git()?)
    }

    /// Resolves conflicted `path` with `content`, recorded as `how` ("use both"...).
    ///
    /// # Errors
    /// A write error; then the file stays conflicted.
    pub fn resolve_with(
        &self,
        id: u32,
        path: &str,
        content: &str,
        how: &str,
    ) -> Result<Opened, Error> {
        let action = format!("Resolve {path} ({how})");
        let paths = [path.to_owned()];
        self.write_destructive(id, &action, &paths, |repo, git| {
            repo.resolve_with(git, path, content)
        })
    }

    /// Resolves conflicted `path` by keeping one side whole.
    ///
    /// # Errors
    /// A write error; then the file stays conflicted.
    pub fn resolve_side(&self, id: u32, path: &str, side: Side) -> Result<Opened, Error> {
        let which = match side {
            Side::Yours => "keep yours",
            Side::Theirs => "keep theirs",
        };
        let action = format!("Resolve {path} ({which})");
        let paths = [path.to_owned()];
        self.write_destructive(id, &action, &paths, |repo, git| {
            repo.resolve_side(git, path, side)
        })
    }

    /// Aborts the merge in progress; undoable like any discard.
    ///
    /// # Errors
    /// git's error.
    pub fn merge_abort(&self, id: u32) -> Result<Opened, Error> {
        self.write_destructive_with(
            id,
            "Abort merge",
            |repo, git| repo.merge_paths(git, "MERGE_HEAD"),
            |repo, git| repo.merge_abort(git),
        )
    }

    /// Commits the resolved merge.
    ///
    /// # Errors
    /// [`Error::Refused`] while files are conflicted, or git's error (a hook).
    pub fn merge_commit(&self, id: u32, message: &str) -> Result<Opened, Error> {
        self.write(id, "Commit merge", |repo, git| {
            repo.merge_commit(git, message)
        })
    }

    /// Rebases the current branch onto `onto`; stops on conflicts. Undoable.
    ///
    /// # Errors
    /// [`Error::Refused`] while another operation is in progress, or git's error.
    pub fn rebase(&self, id: u32, onto: &str) -> Result<Opened, Error> {
        let action = format!("Rebase onto {onto}");
        self.write_destructive_with(
            id,
            &action,
            |repo, git| repo.rebase_paths(git, onto),
            |repo, git| repo.rebase(git, onto).map(drop),
        )
    }

    /// The rebase in progress in repo `id`, if any.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or a read error.
    pub fn rebase_state(&self, id: u32) -> Result<Option<RebaseState>, Error> {
        self.get(id)?.repo.rebase_state(&*self.git()?)
    }

    /// Continues, skips the current commit of, or aborts the rebase in progress.
    ///
    /// # Errors
    /// [`Error::Refused`] while files are conflicted (continue), or git's error.
    pub fn rebase_step(&self, id: u32, step: RebaseStep) -> Result<Opened, Error> {
        let action = match step {
            RebaseStep::Continue => "Continue rebase",
            RebaseStep::Skip => "Skip commit in rebase",
            RebaseStep::Abort => "Abort rebase",
        };
        self.write_destructive_with(
            id,
            action,
            |repo, git| repo.rebase_paths_in_progress(git),
            |repo, git| match step {
                RebaseStep::Continue => repo.rebase_continue(git).map(drop),
                RebaseStep::Skip => repo.rebase_skip(git).map(drop),
                RebaseStep::Abort => repo.rebase_abort(git),
            },
        )
    }

    /// The history plan of repo `id` from commit `from` up to HEAD.
    ///
    /// # Errors
    /// See [`Repo::history_plan`].
    pub fn history_plan(&self, id: u32, from: &str) -> Result<HistoryPlan, Error> {
        self.get(id)?.repo.history_plan(&*self.git()?, from)
    }

    /// Predicts `steps` replayed onto `onto` and lays out the graph with the
    /// result drawn in, for [`Session::preview_rows`]. Touches nothing. A newer
    /// preview of the same repo stops this one.
    ///
    /// # Errors
    /// See [`Repo::predict_plan`].
    pub fn plan_preview(
        &self,
        id: u32,
        onto: &str,
        base: &str,
        steps: &[Step],
    ) -> Result<PlanPreview, Error> {
        let open = self.get(id)?;
        let git = &self.git()?;
        let cancel = Cancel::default();
        if let Some(older) = lock(&self.predictions).insert(id, cancel.clone()) {
            older.cancel();
        }
        let prediction = open.repo.predict_plan(git, onto, base, steps, &cancel)?;
        let ghosts = open.repo.plan_ghosts(steps, &prediction)?;
        // In-process: the plan editor asks again on every edit, one rev per step.
        let gix = open.repo.gix();
        let oid = |rev: &str| -> Result<gix::ObjectId, Error> {
            Ok(gix
                .rev_parse_single(rev)
                .map_err(repo::read_err)?
                .object()
                .map_err(repo::read_err)?
                .peel_to_commit()
                .map_err(repo::read_err)?
                .id)
        };
        let replaced = steps
            .iter()
            .map(|s| oid(&s.id))
            .collect::<Result<Vec<_>, _>>()?;
        let graph = open
            .graph
            .preview(oid("HEAD")?, oid(onto)?, ghosts, &replaced)?;
        let rows = graph.len();
        let mut previews = lock(&self.previews);
        // A newer plan's preview isn't replaced by an older one finishing late.
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        previews.insert(id, Arc::new(graph));
        Ok(PlanPreview { prediction, rows })
    }

    /// Rows of the last [`Session::plan_preview`] of repo `id`.
    ///
    /// # Errors
    /// [`Error::Refused`] when there is no preview, or a read error.
    pub fn preview_rows(&self, id: u32, start: usize, count: usize) -> Result<Vec<Row>, Error> {
        let open = self.get(id)?;
        let graph = lock(&self.previews)
            .get(&id)
            .cloned()
            .ok_or_else(|| Error::Refused("no plan is being previewed".into()))?;
        graph.rows(&open.repo, start, count)
    }

    /// Runs a history plan: `git rebase -i` onto `onto`. Stops on a conflict or
    /// an Edit step. One op-log entry, so Ctrl+Z undoes the whole rebase.
    ///
    /// # Errors
    /// See [`Repo::run_plan`].
    pub fn run_plan(
        &self,
        id: u32,
        onto: &str,
        base: &str,
        steps: &[Step],
        update_refs: bool,
    ) -> Result<Opened, Error> {
        let started = Instant::now();
        let action = self.exclusive(id, "Edit history", |open, git| {
            let branch = open.repo.ensure_can_edit()?;
            let moved = open.repo.resolves_to(git, onto, base)?;
            let paths = open.repo.rebase_paths(git, onto)?;
            let action = Repo::plan_label(&branch, (!moved).then_some(onto), steps);
            lock(&self.previews).remove(&id);
            OpLog::for_repo(&open.repo).record_destructive(
                &open.repo,
                git,
                &action,
                &paths,
                || {
                    open.repo
                        .run_plan(git, onto, base, steps, update_refs)
                        .map(drop)
                },
            )?;
            Ok(action)
        })?;
        self.record_timing(&action, started);
        self.refresh(id)
    }

    /// Rewords the HEAD commit; undoable.
    ///
    /// # Errors
    /// See [`Repo::reword_head`].
    pub fn reword_head(&self, id: u32, message: &str) -> Result<Opened, Error> {
        let subject = message.lines().next().unwrap_or_default();
        let action = format!("Reword \"{subject}\"");
        self.write(id, &action, |repo, git| repo.reword_head(git, message))
    }

    /// Folds `commit` into its parent or drops it, at once; undoable.
    ///
    /// # Errors
    /// See [`Repo::quick_steps`] and [`Repo::run_plan`].
    pub fn quick_edit(&self, id: u32, commit: &str, action: Action) -> Result<Opened, Error> {
        let started = Instant::now();
        let label = self.exclusive(id, "Edit history", |open, git| {
            let (base, steps) = open.repo.quick_steps(git, commit, action)?;
            let subject = open.repo.subject(git, commit)?;
            let label = match action {
                Action::Fixup => format!("Fixup \"{subject}\" into its parent"),
                _ => format!("Drop \"{subject}\""),
            };
            let paths = open.repo.rebase_paths(git, &base)?;
            OpLog::for_repo(&open.repo).record_destructive(
                &open.repo,
                git,
                &label,
                &paths,
                || {
                    open.repo
                        .run_plan(git, &base, &base, &steps, false)
                        .map(drop)
                },
            )?;
            Ok(label)
        })?;
        self.record_timing(&label, started);
        self.refresh(id)
    }

    /// The op log of repo `id`, newest first.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or [`Error::Read`] when the log can't be read.
    pub fn op_log(&self, id: u32) -> Result<Vec<OpEntry>, Error> {
        let open = self.get(id)?;
        let entries = OpLog::for_repo(&open.repo).entries()?;
        Ok(entries.iter().rev().map(OpEntry::from).collect())
    }

    /// Returns the repo to how it was just before entry `entry_id`, by undoing
    /// it and everything after it, one by one (each step checked as Ctrl+Z is).
    /// Redo still walks forward again.
    ///
    /// # Errors
    /// [`Error::Refused`] when the entry is unknown or already undone, or a step
    /// is refused (the steps before it stay undone).
    pub fn restore_to(&self, id: u32, entry_id: u64) -> Result<Reverted, Error> {
        let action = self.exclusive(id, "Restore", |open, git| {
            OpLog::for_repo(&open.repo).undo_to(&open.repo, git, entry_id)
        })?;
        Ok(Reverted {
            opened: self.refresh(id)?,
            action,
        })
    }

    /// Puts back the files a destructive entry (a discard) changed, as a new
    /// undoable action; later actions stay.
    ///
    /// # Errors
    /// [`Error::Refused`] when the entry changed no files, or a write error.
    pub fn restore_files(&self, id: u32, entry_id: u64) -> Result<Opened, Error> {
        let started = Instant::now();
        let action = self.exclusive(id, "Restore files", |open, git| {
            let log = OpLog::for_repo(&open.repo);
            let entry = log
                .entries()?
                .into_iter()
                .find(|e| e.id == entry_id)
                .ok_or_else(|| Error::Refused(format!("op-log entry {entry_id} is gone")))?;
            let action = format!("Restore files from \"{}\"", entry.action);
            log.record_destructive(&open.repo, git, &action, &entry.paths, || {
                log.restore_entry_files(&open.repo, git, entry_id)
            })?;
            Ok(action)
        })?;
        self.record_timing(&action, started);
        self.refresh(id)
    }

    /// Undoes the newest recorded action.
    ///
    /// # Errors
    /// See [`OpLog::undo`].
    pub fn undo(&self, id: u32) -> Result<Reverted, Error> {
        let action = self.exclusive(id, "Undo", |open, git| {
            OpLog::for_repo(&open.repo).undo(&open.repo, git)
        })?;
        Ok(Reverted {
            opened: self.refresh(id)?,
            action,
        })
    }

    /// Redoes the oldest undone action.
    ///
    /// # Errors
    /// See [`OpLog::redo`].
    pub fn redo(&self, id: u32) -> Result<Reverted, Error> {
        let action = self.exclusive(id, "Redo", |open, git| {
            OpLog::for_repo(&open.repo).redo(&open.repo, git)
        })?;
        Ok(Reverted {
            opened: self.refresh(id)?,
            action,
        })
    }

    /// Creates branch `name` at `at` (or HEAD when `None`), optionally checking
    /// it out. Undoable with Ctrl+Z.
    ///
    /// # Errors
    /// [`Error::Command`] or [`Error::Refused`] when the branch can't be created.
    pub fn create_branch(
        &self,
        id: u32,
        name: &str,
        at: Option<&str>,
        checkout: bool,
    ) -> Result<Opened, Error> {
        let started = Instant::now();
        let trimmed = name.trim();
        let action = format!("Create branch {trimmed}");
        self.exclusive(id, &action, |open, git| {
            let paths = if checkout {
                match at {
                    Some(target) => open.repo.checkout_rev_paths(git, target)?,
                    None => Vec::new(),
                }
            } else {
                Vec::new()
            };
            let log = OpLog::for_repo(&open.repo);
            if paths.is_empty() {
                log.record(&open.repo, git, &action, || {
                    open.repo.create_branch(git, trimmed, at, checkout)
                })
            } else {
                log.record_destructive(&open.repo, git, &action, &paths, || {
                    open.repo.create_branch(git, trimmed, at, checkout)
                })
            }
        })?;
        self.record_timing(&action, started);
        self.refresh(id)
    }

    /// Renames local branch `old` to `new`; undoable with Ctrl+Z.
    ///
    /// # Errors
    /// See [`Repo::rename_branch`].
    pub fn rename_branch(&self, id: u32, old: &str, new: &str) -> Result<Opened, Error> {
        let trimmed = new.trim();
        let action = format!("Rename {old} to {trimmed}");
        self.write(id, &action, |repo, git| {
            repo.rename_branch(git, old, trimmed)
        })
    }

    /// Deletes local branch `name`; undoable with Ctrl+Z.
    ///
    /// # Errors
    /// See [`Repo::delete_branch`].
    pub fn delete_branch(&self, id: u32, name: &str, force: bool) -> Result<Opened, Error> {
        let action = format!("Delete branch {name}");
        self.write(id, &action, |repo, git| {
            repo.delete_branch(git, name, force)
        })
    }

    /// Sets or clears the upstream tracking branch of `branch`.
    ///
    /// # Errors
    /// See [`Repo::set_upstream`].
    pub fn set_upstream(
        &self,
        id: u32,
        branch: &str,
        upstream: Option<&str>,
    ) -> Result<Opened, Error> {
        self.exclusive(id, &format!("Set upstream of {branch}"), |open, git| {
            open.repo.set_upstream(git, branch, upstream)
        })?;
        self.refresh_inner(id, RefreshKind::RefsOnly, true)
    }

    /// Creates and checks out local branch `local_name` tracking `remote_branch`;
    /// undoable with Ctrl+Z.
    ///
    /// # Errors
    /// See [`Repo::checkout_remote`].
    pub fn checkout_remote(
        &self,
        id: u32,
        remote_branch: &str,
        local_name: &str,
    ) -> Result<Opened, Error> {
        let trimmed = local_name.trim();
        let action = format!("Check out {trimmed} ({remote_branch})");
        self.write_destructive_with(
            id,
            &action,
            |repo, git| repo.checkout_rev_paths(git, remote_branch),
            |repo, git| repo.checkout_remote(git, remote_branch, trimmed),
        )
    }

    /// Checks out one of [`Repo::checkout_options`]; undoable with Ctrl+Z.
    ///
    /// # Errors
    /// See [`Repo::run_checkout`].
    pub fn checkout_option(&self, id: u32, option: &CheckoutOption) -> Result<Opened, Error> {
        let (action, rev) = match option {
            CheckoutOption::Switch { branch } => return self.checkout(id, branch),
            CheckoutOption::Track { remote, local, .. } => {
                return self.checkout_remote(id, remote, local);
            }
            CheckoutOption::FastForward { branch, remote } => (
                format!("Check out {branch} and fast-forward to {remote}"),
                remote,
            ),
            CheckoutOption::Detach { commit } => (
                format!("Check out {} (detached)", short_ref(commit)),
                commit,
            ),
        };
        self.write_destructive_with(
            id,
            &action,
            |repo, git| repo.checkout_rev_paths(git, rev),
            |repo, git| repo.run_checkout(git, option),
        )
    }

    /// Stashes every change, untracked files included, then checks `option` out, as one
    /// Ctrl+Z. The stash is named "before switching to …" on the branch left.
    ///
    /// # Errors
    /// See [`Repo::run_checkout`]; the changes are then back as they were.
    pub fn stash_and_checkout(&self, id: u32, option: &CheckoutOption) -> Result<Opened, Error> {
        let (name, rev) = match option {
            CheckoutOption::Switch { branch } => (branch.clone(), branch),
            CheckoutOption::Track { remote, local, .. } => (local.clone(), remote),
            CheckoutOption::FastForward { branch, remote } => (branch.clone(), remote),
            CheckoutOption::Detach { commit } => (short_ref(commit), commit),
        };
        self.write_destructive_with(
            id,
            &format!("Stash changes and check out {name}"),
            |repo, git| {
                let mut paths = repo.stash_save_paths(true)?;
                paths.extend(repo.checkout_rev_paths(git, rev)?);
                paths.sort();
                paths.dedup();
                Ok(paths)
            },
            |repo, git| {
                repo.stash_save(git, Some(&format!("before switching to {name}")), true)?;
                repo.run_checkout(git, option)
                    .map_err(|err| match repo.stash_put_back(git) {
                        Ok(()) => err,
                        Err(pop) => Error::Refused(format!(
                            "{err}\nYour changes are still in stash@{{0}}, they couldn't be put back: {pop}"
                        )),
                    })
            },
        )
    }

    /// Commits or amends with `message` and `options`; undoable with Ctrl+Z.
    ///
    /// # Errors
    /// See [`Repo::commit_with`].
    pub fn commit_with(
        &self,
        id: u32,
        message: &str,
        options: CommitOptions,
    ) -> Result<Opened, Error> {
        let action = if options.amend {
            label_amend(message)
        } else {
            label_commit(message)
        };
        self.write(id, &action, |repo, git| {
            repo.commit_with(git, message, options)
        })
    }

    /// Resets the current branch to `target` (`soft`, `mixed`, or `hard`).
    /// Hard reset snapshots dirty/changed work-tree files so Ctrl+Z undoes it.
    ///
    /// # Errors
    /// See [`Repo::reset`].
    pub fn reset(&self, id: u32, target: &str, mode: ResetMode) -> Result<Opened, Error> {
        let short = short_ref(target);
        let kind = match mode {
            ResetMode::Soft => "soft",
            ResetMode::Mixed => "mixed",
            ResetMode::Hard => "hard",
        };
        let action = format!("Reset ({kind}) to {short}");
        if mode == ResetMode::Hard {
            self.write_destructive_with(
                id,
                &action,
                |repo, git| repo.reset_hard_paths(git, target),
                |repo, git| repo.reset(git, target, mode),
            )
        } else {
            self.write(id, &action, |repo, git| repo.reset(git, target, mode))
        }
    }

    /// Cherry-picks `commit` onto HEAD; stops on conflicts. Undoable with Ctrl+Z.
    ///
    /// # Errors
    /// See [`Repo::cherry_pick`].
    pub fn cherry_pick(&self, id: u32, commit: &str) -> Result<Opened, Error> {
        let short = short_ref(commit);
        let action = format!("Cherry-pick {short}");
        self.write_destructive_with(
            id,
            &action,
            |repo, git| repo.sequencer_paths(git, commit),
            |repo, git| repo.cherry_pick(git, commit).map(drop),
        )
    }

    /// Reverts `commit` onto HEAD; stops on conflicts. Undoable with Ctrl+Z.
    ///
    /// # Errors
    /// See [`Repo::revert_commit`].
    pub fn revert_commit(&self, id: u32, commit: &str) -> Result<Opened, Error> {
        let short = short_ref(commit);
        let action = format!("Revert {short}");
        self.write_destructive_with(
            id,
            &action,
            |repo, git| repo.sequencer_paths(git, commit),
            |repo, git| repo.revert_commit(git, commit).map(drop),
        )
    }

    /// The cherry-pick or revert stopped on conflicts in repo `id`, if any.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or a read error.
    pub fn sequencer_state(&self, id: u32) -> Result<Option<SequencerState>, Error> {
        self.get(id)?.repo.sequencer_state(&*self.git()?)
    }

    /// Continues or aborts the cherry-pick or revert in progress. Undoable.
    ///
    /// # Errors
    /// See [`Repo::sequencer_step`].
    pub fn sequencer_step(&self, id: u32, step: SequencerStep) -> Result<Opened, Error> {
        let started = Instant::now();
        let action = self.exclusive(id, "Continue", |open, git| {
            let (kind, oid) = open
                .repo
                .sequencer_head()?
                .ok_or_else(|| Error::Refused("no cherry-pick or revert is in progress".into()))?;
            let paths = open.repo.sequencer_paths(git, &oid)?;
            let action = match (kind, step) {
                (SequencerKind::CherryPick, SequencerStep::Continue) => "Continue cherry-pick",
                (SequencerKind::CherryPick, SequencerStep::Abort) => "Abort cherry-pick",
                (SequencerKind::Revert, SequencerStep::Continue) => "Continue revert",
                (SequencerKind::Revert, SequencerStep::Abort) => "Abort revert",
            };
            OpLog::for_repo(&open.repo).record_destructive(
                &open.repo,
                git,
                action,
                &paths,
                || open.repo.sequencer_step(git, step),
            )?;
            Ok(action)
        })?;
        self.record_timing(action, started);
        self.refresh(id)
    }

    /// Saves working-copy changes into a new stash; undoable with Ctrl+Z.
    ///
    /// # Errors
    /// See [`Repo::stash_save`].
    pub fn stash_save(
        &self,
        id: u32,
        message: Option<&str>,
        include_untracked: bool,
    ) -> Result<Opened, Error> {
        let action = match message.map(str::trim).filter(|m| !m.is_empty()) {
            Some(m) => format!("Stash \"{m}\""),
            None => "Stash changes".into(),
        };
        self.write_destructive_with(
            id,
            &action,
            |repo, _| repo.stash_save_paths(include_untracked),
            |repo, git| repo.stash_save(git, message, include_untracked),
        )
    }

    /// Saves only `paths`' changes (with their changed `.meta`s) into a new stash; undoable with Ctrl+Z.
    ///
    /// # Errors
    /// See [`Repo::stash_files`].
    pub fn stash_files(
        &self,
        id: u32,
        message: Option<&str>,
        paths: &[String],
    ) -> Result<Opened, Error> {
        let started = Instant::now();
        let action = self.exclusive_paths(id, "Stash", |open, git| {
            let status = open.repo.status_of(&with_meta_partners(paths))?;
            let (paths, _) = unity::expand_meta_pairs_for(&status, paths, unity::MetaPairMode::Any);
            let action = label_paths("Stash", &paths);
            OpLog::for_repo(&open.repo).record_destructive(
                &open.repo,
                git,
                &action,
                &paths,
                || open.repo.stash_files(git, message, &paths),
            )?;
            Ok((action, paths))
        })?;
        self.record_timing(&action, started);
        self.refresh(id)
    }

    /// Adds the pattern covering `path` at `scope` to `.gitignore`; undoable with Ctrl+Z.
    ///
    /// # Errors
    /// See [`Repo::ignore`].
    pub fn ignore(&self, id: u32, path: &str, scope: IgnoreScope) -> Result<Opened, Error> {
        self.write_destructive_with(
            id,
            &format!("Ignore {path}"),
            |_, _| Ok(vec![GITIGNORE.to_owned()]),
            |repo, _| repo.ignore(path, scope),
        )
    }

    /// Applies `stash@{index}` to the working copy; undoable with Ctrl+Z.
    ///
    /// # Errors
    /// See [`Repo::stash_apply`].
    pub fn stash_apply(&self, id: u32, index: usize) -> Result<Opened, Error> {
        let action = format!("Apply stash@{{{index}}}");
        self.write_destructive_with(
            id,
            &action,
            |repo, _| repo.stash_paths(index),
            |repo, git| repo.stash_apply(git, index),
        )
    }

    /// Applies `stash@{index}` and removes it on success; undoable with Ctrl+Z.
    ///
    /// # Errors
    /// See [`Repo::stash_pop`].
    pub fn stash_pop(&self, id: u32, index: usize) -> Result<Opened, Error> {
        let action = format!("Pop stash@{{{index}}}");
        self.write_destructive_with(
            id,
            &action,
            |repo, _| repo.stash_paths(index),
            |repo, git| repo.stash_pop(git, index),
        )
    }

    /// Drops `stash@{index}`; undoable with Ctrl+Z.
    ///
    /// # Errors
    /// See [`Repo::stash_drop`].
    pub fn stash_drop(&self, id: u32, index: usize) -> Result<Opened, Error> {
        let action = format!("Drop stash@{{{index}}}");
        self.write(id, &action, |repo, git| repo.stash_drop(git, index))
    }

    /// Fetches every remote of repo `id`, reporting progress, then refreshes.
    /// [`Session::cancel`] stops it. Not recorded in the op log: it only moves
    /// remote-tracking refs.
    ///
    /// # Errors
    /// [`Error::Refused`] when a remote task is already running,
    /// [`Error::Cancelled`], or git's error.
    pub fn fetch(
        &self,
        id: u32,
        prune: bool,
        mut on_progress: impl FnMut(Progress),
    ) -> Result<Opened, Error> {
        let open = self.get(id)?;
        let prev_version = open.graph_version;
        let git = &self.git()?;
        let _refs_paused = self.pause_refs(id);
        let spec = JobSpec::new(JobKind::Fetch, "Fetch").steps(&["Fetch", "Update view"]);
        let res = self.run_task(id, spec, |job, cancel| {
            let mut on_progress = |p: Progress| {
                job.progress(&p);
                on_progress(p);
            };
            job.step("Fetch");
            open.repo.fetch(git, prune, &mut on_progress, cancel)?;
            job.step("Update view");
            on_progress(Progress::uncancellable_step("Updating view"));
            self.refresh_inner(id, RefreshKind::RefsOnly, false)
        })?;
        if res.graph_version != prev_version
            && let Ok(current) = self.get(id)
        {
            self.maybe_auto_maintain(&current);
        }
        Ok(res)
    }

    /// Fetches the current branch's upstream remote and integrates changes using
    /// `strategy`. Honouring `pull.rebase` / `pull.ff` (defaulting to fast-forward
    /// only) when `strategy` is [`PullStrategy::Auto`]. Undoable locally.
    ///
    /// # Errors
    /// [`Error::Refused`], [`Error::Cancelled`], or git's error.
    pub fn pull(
        &self,
        id: u32,
        strategy: PullStrategy,
        remember: bool,
        mut on_progress: impl FnMut(Progress),
    ) -> Result<PullResult, Error> {
        let open = self.get(id)?;
        let git = &self.git()?;
        open.repo.ensure_idle()?;
        let target = open.repo.pull_target()?;
        let refs_paused = self.pause_refs(id);
        let spec = JobSpec::new(JobKind::Pull, format!("Pull {}", target.upstream_short)).steps(&[
            "Fetch",
            "LFS files",
            "Update files",
            "Update view",
        ]);
        // One slot from the fetch to the end: a job queued behind this one waits for all of it.
        self.run_task(id, spec, |job, cancel| {
            let mut on_progress = |p: Progress| {
                job.progress(&p);
                on_progress(p);
            };
            job.step("Fetch");
            on_progress(Progress::step(&match &target.remote {
                Some(remote) => format!("Fetching {remote}"),
                None => "Fetching".to_owned(),
            }));
            open.repo.fetch_remote(
                git,
                target.remote.as_deref(),
                false,
                &mut on_progress,
                cancel,
            )?;
            let (_ahead, behind) = open.repo.upstream_counts(&target.upstream_full)?;
            // Downloaded up front: the checkout's LFS filter would fetch each file in turn.
            if behind > 0
                && let Some(remote) = &target.remote
            {
                job.step("LFS files");
                open.repo.fetch_lfs_for_pull(
                    git,
                    remote,
                    &target.upstream_full,
                    false,
                    &mut on_progress,
                    cancel,
                )?;
            }
            if behind == 0 {
                job.step("Update view");
                on_progress(Progress::uncancellable_step("Updating view"));
                return Ok(PullResult {
                    opened: self.refresh_inner(id, RefreshKind::RefsOnly, false)?,
                    outcome: PullOutcome::UpToDate,
                    lfs: None,
                });
            }
            drop(refs_paused);
            job.step("Update files");
            self.pull_integrate(
                id,
                &open,
                &target,
                strategy,
                remember,
                job,
                cancel,
                &mut on_progress,
            )
        })
    }

    /// The rest of [`Session::pull`] once the upstream is fetched: brings it in,
    /// follows partial LFS, refreshes.
    #[allow(clippy::too_many_arguments)]
    fn pull_integrate(
        &self,
        id: u32,
        open: &OpenRepo,
        target: &crate::remote::PullTarget,
        strategy: PullStrategy,
        remember: bool,
        job: &JobRun,
        cancel: &Cancel,
        on_progress: &mut dyn FnMut(Progress),
    ) -> Result<PullResult, Error> {
        if remember && matches!(strategy, PullStrategy::Merge | PullStrategy::Rebase) {
            self.exclusive(id, "Remember pull strategy", |open, git| {
                open.repo
                    .set_pull_rebase(git, strategy == PullStrategy::Rebase)
            })?;
        }
        let reload_config = remember || config_stamp(&open.repo) != open.config_stamp;
        let effective = match strategy {
            PullStrategy::Auto => open.repo.configured_pull_strategy_with(reload_config)?,
            other => other,
        };
        // The fetch moved remote refs whatever happens next: the view follows either way.
        let integrated = self
            .integrate(id, target, effective, on_progress)
            .and_then(|outcome| {
                if !matches!(
                    outcome,
                    PullOutcome::FastForwarded | PullOutcome::Merged | PullOutcome::Rebased
                ) {
                    return Ok((outcome, None));
                }
                let mut followed = partial_lfs::update(
                    &*self.git()?,
                    &self.get(id)?.repo,
                    None,
                    Some(partial_lfs::ask_above()),
                    &|step| self.exclusive(id, "Follow LFS scenes", |_, _| step()),
                    on_progress,
                    cancel,
                )?;
                lock(&self.lfs_follow).remove(&id);
                Ok((outcome, followed.plan.take().map(|_| followed)))
            });
        job.step("Update view");
        match integrated {
            Ok((outcome, lfs)) => {
                on_progress(Progress::uncancellable_step("Updating view"));
                let opened = match outcome {
                    PullOutcome::UpToDate | PullOutcome::Diverged { .. } => {
                        let _refs_paused = self.pause_refs(id);
                        self.refresh_inner(id, RefreshKind::RefsOnly, false)?
                    }
                    PullOutcome::FastForwarded
                    | PullOutcome::Merged
                    | PullOutcome::Rebased
                    | PullOutcome::Conflicts => self.refresh(id)?,
                };
                Ok(PullResult {
                    opened,
                    outcome,
                    lfs,
                })
            }
            Err(e) => {
                let _ = self.refresh(id);
                self.report_change(id);
                Err(e)
            }
        }
    }

    /// Brings the fetched upstream of `target` into the current branch with
    /// `strategy` (fast-forward when it can), as one undoable write.
    fn integrate(
        &self,
        id: u32,
        target: &crate::remote::PullTarget,
        strategy: PullStrategy,
        on_progress: &mut dyn FnMut(Progress),
    ) -> Result<PullOutcome, Error> {
        let upstream = target.upstream_short.as_str();
        let started = Instant::now();
        let (outcome, timing_label) = self.exclusive(id, "Update files", |open, git| {
            let repo = &open.repo;
            let (ahead, behind) = repo.upstream_counts(&target.upstream_full)?;
            if behind == 0 {
                return Ok((PullOutcome::UpToDate, None));
            }
            if strategy == PullStrategy::FfOnly && ahead > 0 {
                return Ok((
                    PullOutcome::Diverged {
                        ahead,
                        behind,
                        upstream: upstream.to_owned(),
                    },
                    None,
                ));
            }
            // The first snapshot of a big work tree hashes every file: minutes, silently.
            on_progress(Progress::uncancellable_step("Saving undo snapshot"));
            let log = OpLog::for_repo(repo);
            if ahead == 0 || strategy == PullStrategy::FfOnly {
                let paths = repo.merge_paths(git, upstream)?;
                let action = format!("Pull {upstream}");
                log.record_destructive(repo, git, &action, &paths, || {
                    on_progress(Progress::uncancellable_step("Updating files"));
                    repo.fast_forward(git, upstream, &mut |mut p| {
                        p.cancellable = false;
                        on_progress(p);
                    })?;
                    on_progress(Progress::uncancellable_step("Saving undo snapshot"));
                    Ok(())
                })?;
                return Ok((PullOutcome::FastForwarded, Some(action)));
            }
            let rebase = match strategy {
                PullStrategy::Rebase => true,
                PullStrategy::Merge => false,
                other => {
                    return Err(Error::Read(format!(
                        "pull strategy {other:?} wasn't resolved"
                    )));
                }
            };
            let (paths, verb) = if rebase {
                (repo.rebase_paths(git, upstream)?, "rebase")
            } else {
                (repo.merge_paths(git, upstream)?, "merge")
            };
            let action = format!("Pull ({verb}) {upstream}");
            let mut stopped = false;
            log.record_destructive(repo, git, &action, &paths, || {
                on_progress(Progress::uncancellable_step("Updating files"));
                stopped = if rebase {
                    repo.rebase(git, upstream)? == RebaseOutcome::Stopped
                } else {
                    repo.merge(git, upstream)? == MergeOutcome::Conflicts
                };
                on_progress(Progress::uncancellable_step("Saving undo snapshot"));
                Ok(())
            })?;
            Ok((
                match (stopped, rebase) {
                    (true, _) => PullOutcome::Conflicts,
                    (false, true) => PullOutcome::Rebased,
                    (false, false) => PullOutcome::Merged,
                },
                Some(action),
            ))
        })?;
        if let Some(action) = timing_label {
            self.record_timing(&action, started);
        }
        Ok(outcome)
    }

    /// Pushes `branch` to `remote`'s `remote_branch`, reporting progress.
    /// Force pushes strictly use `--force-with-lease`. Not recorded in the op log
    /// because pushes cannot be undone remotely.
    ///
    /// # Errors
    /// [`Error::Refused`], [`Error::Cancelled`], or git's error.
    #[allow(clippy::too_many_arguments)]
    pub fn push(
        &self,
        id: u32,
        remote: &str,
        branch: &str,
        remote_branch: &str,
        set_upstream: bool,
        force_with_lease: bool,
        mut on_progress: impl FnMut(Progress),
    ) -> Result<Opened, Error> {
        let open = self.get(id)?;
        let git = &self.git()?;
        let _refs_paused = self.pause_refs(id);
        let title = match (force_with_lease, branch == remote_branch) {
            (false, true) => format!("Push {branch}"),
            (false, false) => format!("Push {branch} to {remote}/{remote_branch}"),
            (true, _) => format!("Force-push {branch}"),
        };
        let spec = JobSpec::new(JobKind::Push, title).steps(&["Push", "Update view"]);
        self.run_task(id, spec, |job, cancel| {
            let mut on_progress = |p: Progress| {
                job.progress(&p);
                on_progress(p);
            };
            job.step("Push");
            open.repo.push(
                git,
                remote,
                branch,
                remote_branch,
                set_upstream,
                force_with_lease,
                &mut on_progress,
                cancel,
            )?;
            job.step("Update view");
            on_progress(Progress::uncancellable_step("Updating view"));
            self.refresh_inner(id, RefreshKind::RefsOnly, set_upstream)
        })
    }

    /// Deletes `branch` on `remote`. Irreversible remotely.
    ///
    /// # Errors
    /// See [`Repo::delete_remote_branch`].
    pub fn delete_remote_branch(
        &self,
        id: u32,
        remote: &str,
        branch: &str,
    ) -> Result<Opened, Error> {
        let open = self.get(id)?;
        let git = &*self.git()?;
        let _refs_paused = self.pause_refs(id);
        let spec = JobSpec::new(JobKind::Push, format!("Delete {remote}/{branch}"));
        self.run_task(id, spec, |_, cancel| {
            open.repo.delete_remote_branch_with_progress(
                git,
                remote,
                branch,
                &mut |_| {},
                cancel,
            )?;
            self.refresh_inner(id, RefreshKind::RefsOnly, false)
        })
    }

    /// Runs `f` as network job `spec` on repo `id`, once the job's turn comes
    /// (see [`Session::start_task`]).
    fn run_task<T>(
        &self,
        id: u32,
        spec: JobSpec,
        f: impl FnOnce(&JobRun, &Cancel) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.as_job(self.repo_job(id, spec)?, |job| {
            let (_slot, cancel) = self.start_task(id, Slot::Queue(job))?;
            f(job, &cancel)
        })
    }

    /// `spec` for repo `id`.
    fn repo_job(&self, id: u32, spec: JobSpec) -> Result<JobSpec, Error> {
        Ok(spec.repo(id, self.get(id)?.repo.root()))
    }

    /// Runs `f` as `spec`'s job: this thread's job while it runs (git's output
    /// goes to its log), ended with `f`'s result. Queued until `f` starts it.
    fn as_job<T>(
        &self,
        spec: JobSpec,
        f: impl FnOnce(&JobRun) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let job = self.jobs.add(spec);
        let res = {
            let _current = jobs::enter(job.handle());
            f(&job)
        };
        job.finish(&res);
        res
    }

    /// Registers repo `id`'s network task. One the user starts cancels the
    /// background fetch and waits for it to stop. A [`Slot::Queue`] task waits
    /// behind anything else on its repo and for one of [`PARALLEL_NETWORK`] slots,
    /// and starts its job; it is skipped ([`Error::Cancelled`]) when the job ahead
    /// of it on the repo fails or is cancelled.
    fn start_task(&self, id: u32, slot: Slot<'_>) -> Result<(TaskSlot<'_>, Cancel), Error> {
        let cancel = match &slot {
            Slot::Queue(job) => job.cancel_token().clone(),
            _ => Cancel::default(),
        };
        self.start_task_with(id, slot, cancel)
    }

    fn start_task_with(
        &self,
        id: u32,
        slot: Slot<'_>,
        cancel: Cancel,
    ) -> Result<(TaskSlot<'_>, Cancel), Error> {
        let key = self.get(id)?.root_key;
        let job = match slot {
            Slot::Queue(job) => job,
            Slot::Background | Slot::Now => {
                let background = matches!(slot, Slot::Background);
                let give_up = Instant::now() + Duration::from_secs(5);
                loop {
                    let mut tasks = lock(&self.tasks);
                    let queued = tasks.queue.iter().any(|w| w.key == key);
                    match tasks.running.get(&key) {
                        None if !queued => {
                            tasks.running.insert(
                                key.clone(),
                                Task {
                                    cancel: cancel.clone(),
                                    background,
                                    counted: false,
                                    job: None,
                                },
                            );
                            return Ok((self.task_slot(key), cancel));
                        }
                        Some(running)
                            if running.background && !background && Instant::now() < give_up =>
                        {
                            running.cancel.cancel();
                            let _ = self.tasks_cv.wait_timeout(tasks, Duration::from_millis(25));
                        }
                        _ => {
                            return Err(Error::Refused(
                                "a remote operation is already running".into(),
                            ));
                        }
                    }
                }
            }
        };
        let mut tasks = lock(&self.tasks);
        let after = tasks
            .queue
            .iter()
            .rev()
            .find(|w| w.key == key)
            .map(|w| (w.job, w.title.clone()))
            .or_else(|| {
                tasks
                    .running
                    .get(&key)
                    .filter(|t| !t.background)
                    .and_then(|t| t.job.clone())
            });
        tasks.queue.push(Waiter {
            key: key.clone(),
            job: job.id(),
            title: job.title(),
            after,
        });
        loop {
            let at = tasks
                .queue
                .iter()
                .position(|w| w.job == job.id())
                .expect("a waiter stays queued until it leaves");
            let skip = tasks.queue[at].after.as_ref().and_then(|(ahead, title)| {
                matches!(
                    self.jobs.state_of(*ahead),
                    Some(JobState::Failed | JobState::Cancelled)
                )
                .then(|| format!("Skipped: {title} didn't finish"))
            });
            if skip.is_some() || cancel.is_cancelled() {
                tasks.queue.remove(at);
                drop(tasks);
                self.tasks_cv.notify_all();
                if let Some(reason) = skip {
                    job.note(reason);
                }
                return Err(Error::Cancelled);
            }
            // The job ahead leaves its slot a moment before it is marked ended:
            // until then, whether this one runs or is skipped isn't known.
            let ahead_live = tasks.queue[at].after.as_ref().and_then(|(ahead, title)| {
                self.jobs
                    .state_of(*ahead)
                    .is_some_and(|s| !s.ended())
                    .then(|| format!("after {title}"))
            });
            match tasks.holds(at).or(ahead_live) {
                None => {
                    if let Some(bg) = tasks.running.get(&key) {
                        // Only a background task can be here: it gives way.
                        bg.cancel.cancel();
                    } else {
                        tasks.queue.remove(at);
                        tasks.running.insert(
                            key.clone(),
                            Task {
                                cancel: cancel.clone(),
                                background: false,
                                counted: true,
                                job: Some((job.id(), job.title())),
                            },
                        );
                        drop(tasks);
                        job.start();
                        return Ok((self.task_slot(key), cancel));
                    }
                }
                Some(reason) => job.waiting(Some(reason)),
            }
            tasks = self
                .tasks_cv
                .wait_timeout(tasks, Duration::from_millis(50))
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }

    fn task_slot(&self, key: PathBuf) -> TaskSlot<'_> {
        TaskSlot {
            tasks: &self.tasks,
            tasks_cv: &self.tasks_cv,
            key,
        }
    }

    /// Cancels repo `id`'s running remote task. Returns whether one was running.
    pub fn cancel(&self, id: u32) -> bool {
        let Some(key) = self.get(id).ok().map(|o| o.root_key) else {
            return false;
        };
        match lock(&self.tasks).running.get(&key) {
            Some(task) => {
                task.cancel.cancel();
                true
            }
            None => false,
        }
    }

    /// Every job, live first, then ended ones newest first.
    #[must_use]
    pub fn jobs(&self) -> &Jobs {
        &self.jobs
    }

    /// Stages `hunk` of `path` in repo `id`, undoable via Ctrl+Z.
    ///
    /// # Errors
    /// As [`Session::write`] / [`Repo::stage_hunk`].
    pub fn stage_hunk(
        &self,
        id: u32,
        path: &str,
        hunk: crate::worktree::HunkHeader,
    ) -> Result<Opened, Error> {
        let action = format!("Stage hunk in {path}");
        self.write_paths(id, &action, &[path.to_owned()], |repo, git| {
            repo.stage_hunk(git, path, hunk)
        })
    }

    /// Unstages `hunk` of `path` in repo `id`, undoable via Ctrl+Z.
    ///
    /// # Errors
    /// As [`Session::write`] / [`Repo::unstage_hunk`].
    pub fn unstage_hunk(
        &self,
        id: u32,
        path: &str,
        hunk: crate::worktree::HunkHeader,
    ) -> Result<Opened, Error> {
        let action = format!("Unstage hunk in {path}");
        self.write_paths(id, &action, &[path.to_owned()], |repo, git| {
            repo.unstage_hunk(git, path, hunk)
        })
    }

    /// Discards `hunk` of `path` in repo `id`, snapshotting first for Ctrl+Z.
    ///
    /// # Errors
    /// As [`Session::write_destructive`] / [`Repo::discard_hunk`].
    pub fn discard_hunk(
        &self,
        id: u32,
        path: &str,
        hunk: crate::worktree::HunkHeader,
    ) -> Result<Opened, Error> {
        let action = format!("Discard hunk in {path}");
        let paths = [path.to_owned()];
        self.write_destructive(id, &action, &paths, |repo, git| {
            repo.discard_hunk(git, path, hunk)
        })
    }

    /// Lists configured remotes for repo `id`.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Command`].
    pub fn remote_list(&self, id: u32) -> Result<Vec<crate::remotes::RemoteInfo>, Error> {
        crate::remotes::list(&*self.git()?, self.get(id)?.repo.root())
    }

    /// Updates a remote URL (or push URL) and returns the refreshed remote list.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Command`].
    pub fn remote_set_url(
        &self,
        id: u32,
        name: &str,
        url: &str,
        push: bool,
    ) -> Result<Vec<crate::remotes::RemoteInfo>, Error> {
        self.exclusive(id, &format!("Set URL of {name}"), |open, git| {
            crate::remotes::set_url(git, open.repo.root(), name, url, push)?;
            crate::remotes::list(git, open.repo.root())
        })
    }

    /// Adds a remote and returns the refreshed remote list.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Command`].
    pub fn remote_add(
        &self,
        id: u32,
        name: &str,
        url: &str,
    ) -> Result<Vec<crate::remotes::RemoteInfo>, Error> {
        self.exclusive(id, &format!("Add remote {name}"), |open, git| {
            crate::remotes::add(git, open.repo.root(), name, url)?;
            crate::remotes::list(git, open.repo.root())
        })
    }

    /// Renames a remote and returns the refreshed remote list.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Command`].
    pub fn remote_rename(
        &self,
        id: u32,
        from: &str,
        to: &str,
    ) -> Result<Vec<crate::remotes::RemoteInfo>, Error> {
        self.exclusive(id, &format!("Rename remote {from} to {to}"), |open, git| {
            crate::remotes::rename(git, open.repo.root(), from, to)?;
            crate::remotes::list(git, open.repo.root())
        })
    }

    /// Removes a remote and returns the refreshed remote list.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Command`].
    pub fn remote_remove(
        &self,
        id: u32,
        name: &str,
    ) -> Result<Vec<crate::remotes::RemoteInfo>, Error> {
        self.exclusive(id, &format!("Remove remote {name}"), |open, git| {
            crate::remotes::remove(git, open.repo.root(), name)?;
            crate::remotes::list(git, open.repo.root())
        })
    }

    /// Reads SSH overview for git's SSH binary, optionally matching remotes of repo `id`.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Refused`] / [`Error::Command`].
    pub fn ssh_overview(&self, id: Option<u32>) -> Result<crate::ssh::SshOverview, Error> {
        let git = self.git()?;
        let targets = if let Some(id) = id {
            let remotes = crate::remotes::list(&git, self.get(id)?.repo.root())?;
            crate::remotes::ssh_targets(&remotes)
        } else {
            Vec::new()
        };
        crate::ssh::Ssh::for_git(&git)?.overview(&targets)
    }

    /// Fetches LFS locks for repo `id` and records the held count in `library`.
    ///
    /// # Errors
    /// As [`Session::lfs_locks`] or [`crate::library::LibraryStore::record_locks`].
    pub fn lfs_locks_and_record(
        &self,
        id: u32,
        library: &crate::library::LibraryStore,
    ) -> Result<Vec<LfsLock>, Error> {
        let locks = self.lfs_locks(id)?;
        let root = self.get(id)?.repo.root().to_path_buf();
        library.record_locks(&root, &locks)?;
        Ok(locks)
    }

    /// Fetches all remotes in parallel across `paths`, coordinating with active repo tasks,
    /// reporting each completed repo through `on_progress`, and refreshing `library` summaries.
    ///
    /// # Errors
    /// [`Error::Cancelled`] if cancelled before finishing, or [`Error::Read`] / [`Error::Git`].
    pub fn fetch_paths(
        &self,
        library: &crate::library::LibraryStore,
        paths: &[String],
        cancel: &Cancel,
        on_progress: impl Fn(FetchManyUpdate) + Send + Sync,
    ) -> Result<Vec<crate::library::RepoSummary>, Error> {
        let total = paths.len();
        if total == 0 {
            return Ok(Vec::new());
        }
        let spec = JobSpec::new(
            JobKind::Fetch,
            if total == 1 {
                "Fetch 1 repo".to_owned()
            } else {
                format!("Fetch {total} repos")
            },
        )
        .cancel(cancel.clone());
        self.as_job(spec, |job| {
            job.start();
            self.fetch_paths_in(job, library, paths, cancel, on_progress)
        })
    }

    fn fetch_paths_in(
        &self,
        job: &JobRun,
        library: &crate::library::LibraryStore,
        paths: &[String],
        cancel: &Cancel,
        on_progress: impl Fn(FetchManyUpdate) + Send + Sync,
    ) -> Result<Vec<crate::library::RepoSummary>, Error> {
        let total = paths.len();
        let on_progress = |update: FetchManyUpdate| {
            let name = Path::new(&update.path)
                .file_name()
                .map_or_else(|| update.path.clone(), |n| n.to_string_lossy().into_owned());
            match &update.error {
                None => job.log(jobs::LogKind::Out, format!("fetched {name}")),
                Some(e) => job.log(jobs::LogKind::Error, format!("{name}: {e}")),
            }
            job.progress(&Progress {
                phase: "Fetching repos".to_owned(),
                percent: u8::try_from(update.done * 100 / update.total.max(1)).unwrap_or(100),
                done: update.done as u64,
                total: update.total as u64,
                bytes: None,
                cancellable: true,
            });
            on_progress(update);
        };
        let git = &*self.git()?;
        let done = std::sync::atomic::AtomicUsize::new(0);
        let next = std::sync::atomic::AtomicUsize::new(0);
        let workers = total.clamp(1, 4);
        std::thread::scope(|s| {
            for _ in 0..workers {
                s.spawn(|| {
                    loop {
                        if cancel.is_cancelled() {
                            break;
                        }
                        let idx = next.fetch_add(1, Ordering::Relaxed);
                        if idx >= total {
                            break;
                        }
                        let path = &paths[idx];
                        let err = match repo::open(path) {
                            Ok(r) => {
                                let canonical = path_key(r.root());
                                let _root_guard = match self.try_claim_fetch(canonical.clone()) {
                                    Some(g) => g,
                                    None => {
                                        let n = done.fetch_add(1, Ordering::Relaxed) + 1;
                                        on_progress(FetchManyUpdate {
                                            done: n,
                                            total,
                                            path: path.clone(),
                                            error: Some("already fetching this repository".into()),
                                        });
                                        continue;
                                    }
                                };
                                let open_id = self
                                    .lock()
                                    .iter()
                                    .find(|(_, o)| o.root_key == canonical)
                                    .map(|(&id, _)| id);
                                let res = if let Some(id) = open_id {
                                    match self.start_task_with(id, Slot::Now, cancel.child()) {
                                        Ok((_slot, task_cancel)) => git
                                            .run_with_progress(
                                                r.root(),
                                                &["fetch", "--all", "--prune"],
                                                &mut |_| {},
                                                &task_cancel,
                                            )
                                            .map(drop),
                                        Err(e) => Err(e),
                                    }
                                } else {
                                    git.run_with_progress(
                                        r.root(),
                                        &["fetch", "--all", "--prune"],
                                        &mut |_| {},
                                        cancel,
                                    )
                                    .map(drop)
                                };
                                res.err().map(|e| e.to_string())
                            }
                            Err(e) => Some(e.to_string()),
                        };
                        let n = done.fetch_add(1, Ordering::Relaxed) + 1;
                        on_progress(FetchManyUpdate {
                            done: n,
                            total,
                            path: path.clone(),
                            error: err,
                        });
                    }
                });
            }
        });
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        self.library_summaries(library, paths)
    }

    /// As [`LibraryStore::refresh_summaries`](crate::library::LibraryStore::refresh_summaries),
    /// with the status a repo open in a tab already has.
    ///
    /// # Errors
    /// [`Error::Read`] if writing the updated cache fails.
    pub fn library_summaries(
        &self,
        library: &crate::library::LibraryStore,
        paths: &[String],
    ) -> Result<Vec<crate::library::RepoSummary>, Error> {
        library.refresh_summaries_with(paths, |path| self.watched_status(path))
    }

    /// The watched open repo at `path` and its status. `None` when there is none, or its folder is gone.
    fn watched_status(&self, path: &Path) -> Option<(Arc<Repo>, crate::repo::Status)> {
        let key = path_key(path);
        let open: Vec<(u32, OpenRepo)> = self
            .lock()
            .iter()
            .filter(|(_, o)| o.root_key == key)
            .map(|(id, o)| (*id, o.clone()))
            .collect();
        let (id, open) = open
            .into_iter()
            .find(|(id, _)| self.watchers().contains_key(id))?;
        if !path.join(".git").exists() {
            return None;
        }
        let status = self.read_status_cached(id, &open, &open.repo, false).ok()?;
        Some((open.repo, status))
    }

    fn try_claim_fetch(&self, root: PathBuf) -> Option<FetchRootGuard<'_>> {
        let mut active = lock(&self.active_fetches);
        if active.insert(root.clone()) {
            Some(FetchRootGuard {
                active: &self.active_fetches,
                root,
            })
        } else {
            None
        }
    }

    /// Stages selected line indices within one hunk of `path`, undoable via Ctrl+Z.
    ///
    /// # Errors
    /// As [`Repo::stage_lines`].
    pub fn stage_lines(&self, id: u32, path: &str, select: &LineSelect) -> Result<Opened, Error> {
        let action = format!("Stage {} lines in {path}", select.lines.len());
        self.write_paths(id, &action, &[path.to_owned()], |repo, git| {
            repo.stage_lines(git, path, select)
        })
    }

    /// Unstages selected line indices within one hunk of `path`, undoable via Ctrl+Z.
    ///
    /// # Errors
    /// As [`Repo::unstage_lines`].
    pub fn unstage_lines(&self, id: u32, path: &str, select: &LineSelect) -> Result<Opened, Error> {
        let action = format!("Unstage {} lines in {path}", select.lines.len());
        self.write_paths(id, &action, &[path.to_owned()], |repo, git| {
            repo.unstage_lines(git, path, select)
        })
    }

    /// Discards selected line indices within one hunk of `path`, snapshotting first for Ctrl+Z.
    ///
    /// # Errors
    /// As [`Repo::discard_lines`].
    pub fn discard_lines(&self, id: u32, path: &str, select: &LineSelect) -> Result<Opened, Error> {
        let action = format!("Discard {} lines in {path}", select.lines.len());
        let paths = [path.to_owned()];
        self.write_destructive(id, &action, &paths, |repo, git| {
            repo.discard_lines(git, path, select)
        })
    }

    /// Updates local git identity for repo `id` and refreshes if config changed.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Command`], or [`Error::Read`].
    pub fn set_repo_identity(&self, id: u32, name: &str, email: &str) -> Result<Opened, Error> {
        self.exclusive(id, "Set your name and email", |open, git| {
            config::write_identity(git, Some(open.repo.root()), name, email)
        })?;
        self.refresh(id)
    }

    /// Inspects `.git/config` health (Bitbucket LFS verify bloat and performance flags) for repo `id`.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Read`].
    pub fn repo_config_health(&self, id: u32) -> Result<config::RepoConfigHealth, Error> {
        let open = self.get(id)?;
        config::inspect_repo_config_health(&open.repo)
    }

    /// Cleans stale Bitbucket LFS verify sections from `.git/config` and optionally sets
    /// `lfs.<host>.access = basic` to stop future bloat.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Refused`], [`Error::Command`], or [`Error::Read`].
    pub fn clean_repo_config(
        &self,
        id: u32,
        set_bitbucket_access: bool,
    ) -> Result<config::RepoConfigHealth, Error> {
        let health = self.exclusive(id, "Clean repo config", |open, git| {
            config::clean_stale_lfs_verify_config(&open.repo, git, set_bitbucket_access)
        })?;
        self.refresh_inner(id, RefreshKind::RefsOnly, true)?;
        Ok(health)
    }

    /// Applies or clears local large-repository git optimizations (`feature.manyFiles`
    /// and `core.fsmonitor`) for repo `id`.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Command`], or [`Error::Read`].
    pub fn optimize_repo_git_config(
        &self,
        id: u32,
        many_files: Option<bool>,
        fsmonitor: Option<bool>,
    ) -> Result<config::RepoConfigHealth, Error> {
        let health = self.exclusive(id, "Optimize git config", |open, git| {
            config::optimize_repo_git_config(&open.repo, git, many_files, fsmonitor)
        })?;
        self.refresh_inner(id, RefreshKind::RefsOnly, true)?;
        Ok(health)
    }

    /// Stages `paths`, auto-pairing matching `.meta` <-> asset changes present in status.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Read`], or git's error.
    pub fn stage(&self, id: u32, paths: &[String]) -> Result<Opened, Error> {
        if paths.is_empty() {
            return Ok(opened(id, &self.get(id)?));
        }
        let started = Instant::now();
        let action = self.exclusive_paths(id, "Stage", |open, git| {
            let (expanded, action) = if unity::find_unity_root(open.repo.root()).is_some() {
                let status = open.repo.status_of(&with_meta_partners(paths))?;
                let (expanded, paired) =
                    unity::expand_meta_pairs_for(&status, paths, unity::MetaPairMode::Stage);
                let action = label_paths_meta("Stage", paths, &expanded, &paired);
                (expanded, action)
            } else {
                (paths.to_vec(), label_paths("Stage", paths))
            };
            OpLog::for_repo(&open.repo)
                .record(&open.repo, git, &action, || open.repo.stage(git, &expanded))?;
            Ok((action, expanded))
        })?;
        self.record_timing(&action, started);
        self.refresh(id)
    }

    /// Unstages `paths`, auto-pairing matching `.meta` <-> asset changes present in status.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Read`], or git's error.
    pub fn unstage(&self, id: u32, paths: &[String]) -> Result<Opened, Error> {
        if paths.is_empty() {
            return Ok(opened(id, &self.get(id)?));
        }
        let started = Instant::now();
        let action = self.exclusive_paths(id, "Unstage", |open, git| {
            let (expanded, action) = if unity::find_unity_root(open.repo.root()).is_some() {
                let status = open.repo.status_of(&with_meta_partners(paths))?;
                let (expanded, paired) =
                    unity::expand_meta_pairs_for(&status, paths, unity::MetaPairMode::Unstage);
                let action = label_paths_meta("Unstage", paths, &expanded, &paired);
                (expanded, action)
            } else {
                (paths.to_vec(), label_paths("Unstage", paths))
            };
            OpLog::for_repo(&open.repo).record(&open.repo, git, &action, || {
                open.repo.unstage(git, &expanded)
            })?;
            Ok((action, expanded))
        })?;
        self.record_timing(&action, started);
        self.refresh(id)
    }

    /// Discards `paths`, auto-pairing matching `.meta` <-> asset changes present in status; undoable.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Read`], or git's error.
    pub fn discard(&self, id: u32, paths: &[String]) -> Result<Opened, Error> {
        if paths.is_empty() {
            return Ok(opened(id, &self.get(id)?));
        }
        let started = Instant::now();
        let action = self.exclusive_paths(id, "Discard", |open, git| {
            let (expanded, action) = if unity::find_unity_root(open.repo.root()).is_some() {
                let status = open.repo.status_of(&with_meta_partners(paths))?;
                let (expanded, paired) =
                    unity::expand_meta_pairs_for(&status, paths, unity::MetaPairMode::Discard);
                let action = label_paths_meta("Discard", paths, &expanded, &paired);
                (expanded, action)
            } else {
                (paths.to_vec(), label_paths("Discard", paths))
            };
            OpLog::for_repo(&open.repo).record_destructive(
                &open.repo,
                git,
                &action,
                &expanded,
                || open.repo.discard(git, &expanded),
            )?;
            Ok((action, expanded))
        })?;
        self.record_timing(&action, started);
        self.refresh(id)
    }

    /// Detects Unity project info and Smart Merge configuration for repo `id`.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Command`].
    pub fn unity_info(&self, id: u32) -> Result<UnityInfo, Error> {
        let open = self.get(id)?;
        unity::detect_unity(&*self.git()?, &open.repo)
    }

    /// Configures Unity Smart Merge in local `.git/config` and `.git/info/attributes` only.
    ///
    /// # Errors
    /// See [`unity::configure_smart_merge`].
    pub fn unity_configure_smart_merge(
        &self,
        id: u32,
        tool_path: Option<&str>,
    ) -> Result<UnityInfo, Error> {
        let info = self.exclusive(id, "Set up Unity Smart Merge", |open, git| {
            unity::configure_smart_merge(git, &open.repo, tool_path)
        })?;
        self.refresh(id)?;
        Ok(info)
    }

    /// Checks changed Unity `.meta` files for missing, orphan, colliding GUID, or case issues.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Read`].
    pub fn unity_meta_issues(&self, id: u32) -> Result<Vec<MetaIssue>, Error> {
        let open = self.get(id)?;
        let status = self.read_status_cached(id, &open, &open.repo, false)?;
        Ok(unity::check_meta_issues(&open.repo, &status))
    }

    /// Re-runs Unity Smart Merge over conflicted Unity YAML files; undoable via Ctrl+Z.
    ///
    /// # Errors
    /// See [`Repo::remerge_unity_files`].
    pub fn unity_remerge_conflicts(&self, id: u32) -> Result<Opened, Error> {
        self.write_destructive_with(
            id,
            "Run Unity Smart Merge",
            |repo, _| repo.conflicted_paths(),
            |repo, git| repo.remerge_unity_files(git).map(drop),
        )
    }

    /// Confirms or unconfirms Unity Smart Merge property changes on `path`; undoable via Ctrl+Z.
    ///
    /// # Errors
    /// See [`Repo::confirm_unity_verify`].
    pub fn unity_confirm_verify(
        &self,
        id: u32,
        path: &str,
        file_id: Option<&str>,
        property: Option<&str>,
        confirmed: bool,
    ) -> Result<Opened, Error> {
        let action = if confirmed {
            format!("Verify Smart Merge in {path}")
        } else {
            format!("Unconfirm Smart Merge in {path}")
        };
        self.write(id, &action, |repo, _| {
            repo.confirm_unity_verify(path, file_id, property, confirmed)
        })
    }

    /// Returns whether Unity Editor lockfile is present AND `range` touches `Assets/`.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Command`].
    pub fn unity_check_open_assets(&self, id: u32, range: &str) -> Result<bool, Error> {
        let open = self.get(id)?;
        let git = &self.git()?;
        let info = unity::detect_unity(git, &open.repo)?;
        if !info.editor_open {
            return Ok(false);
        }
        unity::range_touches_assets(git, open.repo.root(), range)
    }

    /// Git LFS info and host lock support (Bitbucket Cloud disables locks).
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Command`].
    pub fn lfs_info(&self, id: u32) -> Result<LfsInfo, Error> {
        let open = self.get(id)?;
        lfs::lfs_info(&*self.git()?, &open.repo)
    }

    /// Lists Git LFS locks on the remote.
    ///
    /// # Errors
    /// See [`lfs::lfs_locks_list`].
    pub fn lfs_locks(&self, id: u32) -> Result<Vec<LfsLock>, Error> {
        let open = self.get(id)?;
        lfs::lfs_locks_list(&*self.git()?, &open.repo)
    }

    /// Locks `path` with `git lfs lock`.
    ///
    /// # Errors
    /// See [`lfs::lfs_lock`].
    pub fn lfs_lock(&self, id: u32, path: &str) -> Result<(), Error> {
        let open = self.get(id)?;
        lfs::lfs_lock(&*self.git()?, &open.repo, path)
    }

    /// Unlocks `path` with `git lfs unlock`.
    ///
    /// # Errors
    /// See [`lfs::lfs_unlock`].
    pub fn lfs_unlock(&self, id: u32, path: &str, force: bool) -> Result<(), Error> {
        let open = self.get(id)?;
        lfs::lfs_unlock(&*self.git()?, &open.repo, path, force)
    }

    /// Lists active locks held by us on files touched in commits about to be pushed.
    ///
    /// # Errors
    /// See [`lfs::locks_in_push`].
    pub fn lfs_locks_in_push(
        &self,
        id: u32,
        remote: &str,
        remote_branch: &str,
        branch: &str,
    ) -> Result<Vec<LfsLock>, Error> {
        let open = self.get(id)?;
        lfs::locks_in_push(&*self.git()?, &open.repo, remote, remote_branch, branch)
    }

    /// Quiet non-interactive background fetch when repo is idle and stale beyond `min_age_secs`.
    /// Returns `Ok(true)` if fetched and refreshed, `Ok(false)` when skipped or offline.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] if closed.
    pub fn background_refresh(&self, id: u32, min_age_secs: u64) -> Result<bool, Error> {
        let open = self.get(id)?;
        let git = &self.git()?;
        if open.repo.primary_remote_url().is_none() {
            return Ok(false);
        }
        if open.repo.merge_state(git).ok().flatten().is_some()
            || open.repo.rebase_state(git).ok().flatten().is_some()
            || open.repo.sequencer_state(git).ok().flatten().is_some()
        {
            return Ok(false);
        }
        {
            let last = lock(&self.last_bg_refresh);
            if let Some(prev) = last.get(&id)
                && prev.elapsed() < Duration::from_secs(min_age_secs)
            {
                return Ok(false);
            }
        }
        // Gives way to a fetch, pull or push the user starts (they cancel it).
        let _refs_paused = self.pause_refs(id);
        let Ok((_slot, cancel)) = self.start_task(id, Slot::Background) else {
            return Ok(false);
        };
        // Stamped once the task is running, so another poll doesn't pile up behind it.
        lock(&self.last_bg_refresh).insert(id, Instant::now());
        let started = SystemTime::now();
        let spec = JobSpec::new(JobKind::Fetch, "Auto fetch")
            .background()
            .cancel(cancel.clone());
        let mut fetched = false;
        let res = self.as_job(self.repo_job(id, spec)?, |job| {
            job.start();
            git.run_background_cancellable(
                open.repo.root(),
                &[
                    "-c",
                    "maintenance.auto=false",
                    "-c",
                    "gc.auto=0",
                    "fetch",
                    "--all",
                    "--prune",
                ],
                &cancel,
            )?;
            fetched = true;
            // As after a fetch you start: the repo and its caches stay.
            self.refresh_inner(id, RefreshKind::RefsOnly, false)
        });
        match res {
            Ok(_) => Ok(true),
            Err(Error::Cancelled) => {
                open.repo.remove_partial_packs(started);
                Ok(false)
            }
            Err(e) if fetched => Err(e),
            Err(_) => Ok(false),
        }
    }

    /// Quietly downloads the LFS objects the current branch's upstream needs when
    /// the branch is behind it, so a pull later doesn't wait for them. Gives way to
    /// a fetch, pull or push the user starts, like the background fetch.
    /// Returns `Ok(true)` when it downloaded, `Ok(false)` when skipped.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] if closed; git-lfs's error (no network, a missing
    /// object on the server...).
    pub fn prefetch_upstream_lfs(&self, id: u32) -> Result<bool, Error> {
        let open = self.get(id)?;
        let git = &self.git()?;
        let Ok(target) = open.repo.pull_target() else {
            return Ok(false);
        };
        let Some(remote) = &target.remote else {
            return Ok(false);
        };
        if open.repo.upstream_counts(&target.upstream_full)?.1 == 0 {
            return Ok(false);
        }
        let Ok((_slot, cancel)) = self.start_task(id, Slot::Background) else {
            return Ok(false);
        };
        let spec = JobSpec::new(JobKind::Lfs, "LFS prefetch")
            .background()
            .cancel(cancel.clone());
        let res = self.as_job(self.repo_job(id, spec)?, |job| {
            job.start();
            open.repo.fetch_lfs_for_pull(
                git,
                remote,
                &target.upstream_full,
                true,
                &mut |p| job.progress(&p),
                &cancel,
            )
        });
        match res {
            Err(Error::Cancelled) => Ok(false),
            other => other.map(|()| true),
        }
    }

    /// Compares two points of repo `id` (R12-B compare view).
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Refused`] for a side that isn't a commit, or git errors.
    pub fn compare(
        &self,
        id: u32,
        a: &Point,
        b: &Point,
        mode: CompareMode,
    ) -> Result<Comparison, Error> {
        let open = self.get(id)?;
        compare::compare(&*self.git()?, &open.repo, a, b, mode)
    }

    /// Line counts of the files changed between two points of repo `id`.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or as [`compare::stats`].
    pub fn compare_stats(&self, id: u32, from: &Point, to: &Point) -> Result<Vec<FileStat>, Error> {
        compare::stats(&*self.git()?, &self.get(id)?.repo, from, to)
    }

    /// The text diff of `path` between two points of repo `id`.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or [`Error::Read`] when neither side has `path`.
    pub fn compare_file_diff(
        &self,
        id: u32,
        from: &Point,
        to: &Point,
        path: &str,
        ignore_whitespace: bool,
    ) -> Result<FileDiff, Error> {
        compare::file_diff(&self.get(id)?.repo, from, to, path, ignore_whitespace)
    }

    /// The structural Unity YAML diff of `path` between two points of repo `id`.
    ///
    /// # Errors
    /// [`Error::Refused`] for a file that isn't text Unity YAML.
    pub fn compare_unity_diff(
        &self,
        id: u32,
        from: &Point,
        to: &Point,
        path: &str,
    ) -> Result<UnityYamlDiff, Error> {
        compare::unity_diff(&self.get(id)?.repo, from, to, path)
    }

    /// Takes `path` as it is at `rev` into the working copy, staged; undoable.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or git's error.
    pub fn take_version(&self, id: u32, rev: &str, path: &str) -> Result<Opened, Error> {
        let short: String = rev.chars().take(40).collect();
        let action = format!("Take {path} from {short}");
        self.write_destructive(id, &action, &[path.to_owned()], |repo, git| {
            compare::take_version(git, repo, rev, path)
        })
    }

    /// Files changed both in repo `id`'s work and on its upstream (R11-B overlap radar),
    /// from the remote-tracking refs as last fetched. `None` with nothing to compare with.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or git / read failures.
    pub fn overlap(&self, id: u32) -> Result<Option<Overlap>, Error> {
        let open = self.get(id)?;
        overlap::overlap_with(&*self.git()?, &open.repo, || {
            self.read_status_cached(id, &open, &open.repo, false)
        })
    }

    /// Lines added and removed per changed file in repo `id`, line-ending-only changes flagged.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or git / read failures.
    pub fn change_stats(&self, id: u32) -> Result<crate::change_stats::ChangeStats, Error> {
        let open = self.get(id)?;
        let status = self.read_status_cached(id, &open, &open.repo, false)?;
        crate::change_stats::change_stats(&*self.git()?, &open.repo, &status)
    }

    /// Line counts of commit `commit`'s files in repo `id`.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Read`] for an unknown commit, or git failures.
    pub fn commit_stats(
        &self,
        id: u32,
        commit: &str,
    ) -> Result<Vec<crate::change_stats::FileStat>, Error> {
        let open = self.get(id)?;
        crate::change_stats::commit_stats(&*self.git()?, &open.repo, commit)
    }

    /// Line counts of `stash@{index}`'s files in repo `id`.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Refused`] for an unknown stash, or git failures.
    pub fn stash_stats(
        &self,
        id: u32,
        index: usize,
    ) -> Result<Vec<crate::change_stats::FileStat>, Error> {
        let open = self.get(id)?;
        crate::change_stats::stash_stats(&*self.git()?, &open.repo, index)
    }

    /// Whether the overlap radar also checks the main branch in repo `id` (default on).
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or a value that isn't a bool.
    pub fn overlap_main_check(&self, id: u32) -> Result<bool, Error> {
        overlap::main_check(&self.get(id)?.repo)
    }

    /// Turns the overlap radar's main-branch check on or off for repo `id`, in its local config.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or git failures.
    pub fn set_overlap_main_check(&self, id: u32, on: bool) -> Result<(), Error> {
        self.exclusive(id, "Overlap radar setting", |open, git| {
            overlap::set_main_check(git, &open.repo, on)
        })?;
        self.refresh_inner(id, RefreshKind::RefsOnly, true)
            .map(drop)
    }

    /// Lists tags in repo `id`, newest first.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Read`].
    pub fn tags(&self, id: u32) -> Result<Vec<TagInfo>, Error> {
        let open = self.get(id)?;
        open.repo.tags()
    }

    /// Creates a lightweight or annotated tag in repo `id` and refreshes the open view.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Refused`], or [`Error::Command`].
    pub fn create_tag(
        &self,
        id: u32,
        name: &str,
        target: Option<&str>,
        message: Option<&str>,
    ) -> Result<Opened, Error> {
        self.exclusive(id, &format!("Create tag {name}"), |open, git| {
            open.repo.create_tag(git, name, target, message)
        })?;
        self.refresh(id)
    }

    /// Deletes local tag `name` in repo `id` and refreshes the open view.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Command`].
    pub fn delete_tag(&self, id: u32, name: &str) -> Result<Opened, Error> {
        self.exclusive(id, &format!("Delete tag {name}"), |open, git| {
            open.repo.delete_tag(git, name)
        })?;
        self.refresh(id)
    }

    /// Pushes tag `name` to `remote`.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Refused`], [`Error::Cancelled`], or [`Error::Command`].
    pub fn push_tag(&self, id: u32, remote: &str, name: &str) -> Result<(), Error> {
        self.push_tag_with_progress(id, remote, name, |_| {})
    }

    /// Pushes tag `name` to `remote`, reporting progress and supporting cancellation.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Refused`], [`Error::Cancelled`], or [`Error::Command`].
    pub fn push_tag_with_progress(
        &self,
        id: u32,
        remote: &str,
        name: &str,
        mut on_progress: impl FnMut(Progress),
    ) -> Result<(), Error> {
        let open = self.get(id)?;
        let git = &*self.git()?;
        let _refs_paused = self.pause_refs(id);
        let spec = JobSpec::new(JobKind::Push, format!("Push tag {name}"));
        self.run_task(id, spec, |job, cancel| {
            let mut on_progress = |p: Progress| {
                job.progress(&p);
                on_progress(p);
            };
            open.repo
                .push_tag_with_progress(git, remote, name, &mut on_progress, cancel)
        })
    }

    /// Deletes tag `name` from `remote`.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Refused`], [`Error::Cancelled`], or [`Error::Command`].
    pub fn delete_remote_tag(&self, id: u32, remote: &str, name: &str) -> Result<(), Error> {
        self.delete_remote_tag_with_progress(id, remote, name, |_| {})
    }

    /// Deletes tag `name` from `remote`, reporting progress and supporting cancellation.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Refused`], [`Error::Cancelled`], or [`Error::Command`].
    pub fn delete_remote_tag_with_progress(
        &self,
        id: u32,
        remote: &str,
        name: &str,
        mut on_progress: impl FnMut(Progress),
    ) -> Result<(), Error> {
        let open = self.get(id)?;
        let git = &*self.git()?;
        let _refs_paused = self.pause_refs(id);
        let spec = JobSpec::new(JobKind::Push, format!("Delete tag {name} on {remote}"));
        self.run_task(id, spec, |job, cancel| {
            let mut on_progress = |p: Progress| {
                job.progress(&p);
                on_progress(p);
            };
            open.repo
                .delete_remote_tag_with_progress(git, remote, name, &mut on_progress, cancel)
        })
    }

    /// Lists recent commits touching `path` (following renames).
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Command`].
    pub fn file_history(
        &self,
        id: u32,
        path: &str,
        limit: Option<usize>,
    ) -> Result<Vec<FileCommit>, Error> {
        let open = self.get(id)?;
        open.repo
            .file_history(&*self.git()?, path, limit.unwrap_or(200))
    }

    /// Returns line-by-line blame annotations for `path` at `rev` (or worktree HEAD).
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Command`].
    pub fn blame_file(
        &self,
        id: u32,
        path: &str,
        rev: Option<&str>,
    ) -> Result<Vec<BlameLine>, Error> {
        let open = self.get(id)?;
        open.repo.blame_file(&*self.git()?, path, rev)
    }

    /// Returns op log entry counts, byte footprint, and prunable summary for repo `id`.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Read`].
    pub fn op_log_stats(&self, id: u32) -> Result<OpLogStats, Error> {
        let open = self.get(id)?;
        OpLog::for_repo(&open.repo).stats(&open.repo)
    }

    /// Prunes op log entries older than 30 days beyond the most recent 2,000 entries.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Read`].
    pub fn op_log_prune(&self, id: u32) -> Result<OpLogStats, Error> {
        self.exclusive(id, "Prune the op log", |open, git| {
            OpLog::for_repo(&open.repo).prune_now(&open.repo, git, 2000, 30 * 24 * 60 * 60)
        })
    }

    /// Lists recent git reflog entries on HEAD (commits made inside or outside gitgud).
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Command`].
    pub fn outside_reflog(&self, id: u32, limit: Option<usize>) -> Result<Vec<ReflogEntry>, Error> {
        let open = self.get(id)?;
        open.repo
            .outside_reflog(&*self.git()?, limit.unwrap_or(100))
    }

    /// Returns whether `.git/objects/info/commit-graph` (or chain) exists.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`].
    pub fn has_commit_graph(&self, id: u32) -> Result<bool, Error> {
        let open = self.get(id)?;
        Ok(open.repo.has_commit_graph())
    }

    /// Writes `git commit-graph write --reachable --changed-paths` for faster graph loads.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Command`].
    pub fn write_commit_graph(&self, id: u32) -> Result<(), Error> {
        self.exclusive(id, "Write commit-graph", |open, git| {
            open.repo.write_commit_graph(git)
        })
    }

    /// See [`Repo::cache_stats`].
    ///
    /// # Errors
    /// [`Error::UnknownRepo`].
    pub fn cache_stats(&self, id: u32) -> Result<crate::caches::CacheStats, Error> {
        Ok(self.get(id)?.repo.cache_stats())
    }

    /// See [`Repo::clear_unity_caches`]; returns the stats after.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or as [`Repo::clear_unity_caches`].
    pub fn clear_unity_caches(&self, id: u32) -> Result<crate::caches::CacheStats, Error> {
        let repo = self.get(id)?.repo;
        repo.clear_unity_caches()?;
        Ok(repo.cache_stats())
    }

    /// See [`Repo::clear_preview_cache`]; returns the stats after.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or as [`Repo::clear_preview_cache`].
    pub fn clear_preview_cache(&self, id: u32) -> Result<crate::caches::CacheStats, Error> {
        let repo = self.get(id)?.repo;
        repo.clear_preview_cache()?;
        Ok(repo.cache_stats())
    }

    /// [`Repo::repo_cache`] for each repo in `roots` that opens (missing folders are left
    /// out), sharing an open repo's caches when it is open.
    #[must_use]
    pub fn repo_caches(&self, roots: &[PathBuf]) -> Vec<crate::caches::RepoCache> {
        roots
            .par_iter()
            .filter_map(|root| self.repo_at(root).ok())
            .map(|repo| repo.repo_cache())
            .collect()
    }

    /// [`Repo::clear_caches`] for the repo at `root`; returns its caches after.
    ///
    /// # Errors
    /// As [`repo::open`] and [`Repo::clear_caches`].
    pub fn clear_caches_at(&self, root: &Path) -> Result<crate::caches::RepoCache, Error> {
        let repo = self.repo_at(root)?;
        repo.clear_caches()?;
        Ok(repo.repo_cache())
    }

    /// The open repo at `root`, else a fresh one, without touching the open one's caches.
    fn repo_at(&self, root: &Path) -> Result<Arc<Repo>, Error> {
        Ok(self.lookup_open_or_fresh(root, false)?.0)
    }

    /// See [`Repo::shrink_texture`].
    ///
    /// # Errors
    /// [`Error::UnknownRepo`].
    pub fn shrink_texture(
        &self,
        id: u32,
        bytes: &[u8],
        max: u32,
    ) -> Result<Option<Vec<u8>>, Error> {
        Ok(self.get(id)?.repo.shrink_texture(bytes, max))
    }

    /// Prepares the images at `paths` (`version`) for 3D previews in the background, as
    /// the protocol will be asked for them (`max=…`, `gpu=bc`), so opening a scene finds
    /// them ready. Best effort: an image that can't be read now is left for that request
    /// to report; nothing is downloaded from LFS here.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`].
    pub fn warm_textures(
        &self,
        id: u32,
        version: crate::image::Version,
        paths: Vec<String>,
        max: u32,
        bc: bool,
    ) -> Result<(), Error> {
        let repo = self.get(id)?.repo.clone();
        let cancelled = Arc::new(AtomicBool::new(false));
        {
            let mut cancels = lock(&self.warm_cancels);
            if let Some(prev) = cancels.insert(id, cancelled.clone()) {
                prev.store(true, Ordering::Relaxed);
            }
        }
        std::thread::spawn(move || {
            let threads = std::thread::available_parallelism()
                .map_or(1, std::num::NonZero::get)
                .min(2);
            let chunk = paths.len().div_ceil(threads).max(1);
            std::thread::scope(|s| {
                for part in paths.chunks(chunk) {
                    let (repo, version, cancelled) = (&repo, &version, &cancelled);
                    s.spawn(move || {
                        for p in part {
                            if cancelled.load(Ordering::Relaxed) {
                                break;
                            }
                            let Ok(stored) = repo.stored_image(p, version) else {
                                continue;
                            };
                            let _permit = crate::image::preview_permit();
                            if cancelled.load(Ordering::Relaxed) {
                                break;
                            }
                            let _ = repo.preview_texture_owned(stored, max, bc, |stored| {
                                let resolved = repo.lfs_resolve_with_fetch(None, p, stored, 0)?;
                                crate::image::decode_image(p, resolved)
                            });
                        }
                    });
                }
            });
        });
        Ok(())
    }

    /// Image `path` at `version` as git stores it (its content, or its LFS pointer).
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or as [`Repo::stored_image`].
    pub fn stored_image(
        &self,
        id: u32,
        path: &str,
        version: &crate::image::Version,
    ) -> Result<Vec<u8>, Error> {
        self.get(id)?.repo.stored_image(path, version)
    }

    /// Image `path` for 3D previews ([`Repo::preview_texture_owned`]), `stored` being what
    /// [`Session::stored_image`] read; on a miss it is decoded as [`Session::image_bytes`]
    /// does.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or as [`Session::image_bytes`] on a miss.
    pub fn preview_texture(
        &self,
        id: u32,
        path: &str,
        stored: Vec<u8>,
        max: u32,
        bc: bool,
    ) -> Result<crate::image::PreviewTexture, Error> {
        let repo = self.get(id)?.repo.clone();
        repo.preview_texture_owned(stored, max, bc, |stored| {
            let bytes = self.resolve_stored(id, &repo, path, stored)?;
            crate::image::decode_image(path, bytes)
        })
    }

    /// The TerrainData asset `path` at `version` as GLB ([`Repo::terrain_glb`]), its LFS
    /// object fetched first when it is small enough and `fetch` allows.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or as [`Repo::terrain_glb`].
    pub fn terrain_glb(
        &self,
        id: u32,
        path: &str,
        version: &crate::image::Version,
        max: u32,
        fetch: bool,
    ) -> Result<Vec<u8>, Error> {
        let repo = self.get(id)?.repo.clone();
        if fetch {
            self.fetch_pointed(id, &repo, path, &repo.file_at(path, version)?)?;
        }
        repo.terrain_glb(path, version, max)
    }

    /// A model file's meshes as the viewer packed them, kept in repo `id`'s preview cache
    /// under `key` (the file's content, kind and parser version, chosen by the viewer).
    ///
    /// # Errors
    /// [`Error::UnknownRepo`].
    pub fn kept_geometry(&self, id: u32, key: &str) -> Result<Option<Vec<u8>>, Error> {
        let repo = self.get(id)?.repo;
        Ok(crate::disk_cache::DiskCache::new(&repo).geometry(key))
    }

    /// Keeps `bytes` as the packed meshes for `key`; see [`Session::kept_geometry`].
    ///
    /// # Errors
    /// [`Error::UnknownRepo`].
    pub fn keep_geometry(&self, id: u32, key: &str, bytes: &[u8]) -> Result<(), Error> {
        let repo = self.get(id)?.repo;
        crate::disk_cache::DiskCache::new(&repo).put_geometry(key, bytes);
        Ok(())
    }

    /// See [`Repo::compressed_texture`].
    ///
    /// # Errors
    /// [`Error::UnknownRepo`].
    pub fn compressed_texture(
        &self,
        id: u32,
        bytes: &[u8],
        max: u32,
    ) -> Result<Option<Vec<u8>>, Error> {
        Ok(self.get(id)?.repo.compressed_texture(bytes, max))
    }

    /// Structural property diff of a working-copy Unity YAML file (staged or unstaged).
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Refused`], or [`Error::Read`].
    pub fn worktree_unity_diff(
        &self,
        id: u32,
        path: &str,
        side: crate::worktree::Side,
    ) -> Result<UnityYamlDiff, Error> {
        let open = self.get(id)?;
        unity_yaml::worktree_unity_diff(&open.repo, path, side)
    }

    /// Structural property diff of a Unity YAML file in a historical commit.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Refused`], or [`Error::Read`].
    pub fn commit_unity_diff(
        &self,
        id: u32,
        commit: &str,
        path: &str,
    ) -> Result<UnityYamlDiff, Error> {
        let open = self.get(id)?;
        unity_yaml::commit_unity_diff(&open.repo, commit, path)
    }

    /// Whether conflicted `path` can be merged by property, and what that would do (R9).
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or a read failure.
    pub fn property_merge_offer(&self, id: u32, path: &str) -> Result<MergeOffer, Error> {
        unity_merge::offer(&self.get(id)?.repo, path)
    }

    /// Every change in conflicted Unity YAML `path`, clashes first (R9's table).
    ///
    /// # Errors
    /// [`Error::Refused`] when it can't be merged by property.
    pub fn property_merge(&self, id: u32, path: &str) -> Result<PropertyMerge, Error> {
        unity_merge::conflict_merge(&self.get(id)?.repo, path)
    }

    /// Clashes left and integrity issues of `path` merged with `picks`, nothing written.
    ///
    /// # Errors
    /// [`Error::Refused`] when it can't be merged by property or a pick is stale.
    pub fn property_merge_check(
        &self,
        id: u32,
        path: &str,
        picks: &[RowPick],
    ) -> Result<MergeCheck, Error> {
        let (merged, _) = unity_merge::conflict_merged(&self.get(id)?.repo, path, picks)?;
        Ok(MergeCheck {
            unresolved: merged.unresolved,
            issues: merged.issues,
        })
    }

    /// Keeps `path` merged with `picks` as its draft, which the 3D previews read as
    /// `Version::Draft` (R9's result pane); nothing written.
    ///
    /// # Errors
    /// [`Error::Refused`] when it can't be merged by property or a pick is stale.
    pub fn property_merge_draft(
        &self,
        id: u32,
        path: &str,
        picks: &[RowPick],
    ) -> Result<MergeCheck, Error> {
        unity_merge::draft_merge(&self.get(id)?.repo, path, picks)
    }

    /// Writes `path` merged with `picks` and stages it (git's LFS filter stores it); undoable.
    ///
    /// # Errors
    /// [`Error::Refused`] while a clash has no pick, or a write failure.
    pub fn resolve_property_merge(
        &self,
        id: u32,
        path: &str,
        picks: &[RowPick],
    ) -> Result<Opened, Error> {
        let started = Instant::now();
        let action = self.exclusive(id, &format!("Merge {path} by property"), |open, git| {
            let repo = &open.repo;
            let (merged, lfs) = unity_merge::conflict_merged(repo, path, picks)?;
            if merged.unresolved > 0 {
                return Err(Error::Refused(format!(
                    "{path}: {} clash{} still need{} a pick",
                    merged.unresolved,
                    if merged.unresolved == 1 { "" } else { "es" },
                    if merged.unresolved == 1 { "s" } else { "" },
                )));
            }
            let action = format!("Resolve {path} (merged by property)");
            let paths = [path.to_owned()];
            OpLog::for_repo(repo).record_destructive(repo, git, &action, &paths, || {
                if lfs {
                    repo.resolve_with_worktree(git, path, &merged.text)
                } else {
                    repo.resolve_with(git, path, &merged.text)
                }
            })?;
            repo.set_draft(path, None);
            Ok(action)
        })?;
        self.record_timing(&action, started);
        self.refresh(id)
    }

    /// Runs post-merge Unity YAML integrity verification over `paths` in repo `id`.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`].
    pub fn unity_post_merge_check(
        &self,
        id: u32,
        paths: &[String],
    ) -> Result<Vec<UnityIntegrityIssue>, Error> {
        let open = self.get(id)?;
        Ok(unity_yaml::check_repo_unity_integrity(&open.repo, paths))
    }

    /// Inspects `.gitignore`, `.gitattributes`, and Unity EditorSettings `Force Text` status.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Read`].
    pub fn unity_repo_setup_status(&self, id: u32) -> Result<UnityRepoSetupStatus, Error> {
        let open = self.get(id)?;
        unity_yaml::unity_repo_setup_status(&open.repo)
    }

    /// Writes missing standard Unity `.gitignore` and/or `.gitattributes` entries.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Read`].
    pub fn unity_apply_repo_setup(
        &self,
        id: u32,
        write_gitignore: bool,
        write_gitattributes: bool,
    ) -> Result<UnityRepoSetupStatus, Error> {
        self.exclusive(id, "Set up the Unity repo", |open, _| {
            unity_yaml::apply_unity_repo_setup(&open.repo, write_gitignore, write_gitattributes)
        })
    }

    /// Lists all agent proposals in repo `id`, newest first.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Read`].
    pub fn proposals_list(&self, id: u32) -> Result<proposals::Inbox, Error> {
        let open = self.get(id)?;
        proposals::inbox(&open.repo)
    }

    /// Deletes a proposal that can't be read. Not in the op log.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`]; as [`proposals::remove_unreadable`].
    pub fn proposal_remove(&self, id: u32, proposal_id: &str) -> Result<Opened, Error> {
        self.exclusive(id, "Remove an unreadable proposal", |open, git| {
            proposals::remove_unreadable(&open.repo, git, proposal_id)
        })?;
        self.refresh(id)
    }

    /// Reads the diff for one file inside an agent proposal commit.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Refused`], or [`Error::Read`].
    pub fn proposal_file_diff(
        &self,
        id: u32,
        proposal_id: &str,
        path: &str,
    ) -> Result<crate::diff::FileDiff, Error> {
        let open = self.get(id)?;
        proposals::proposal_file_diff(&open.repo, proposal_id, path)
    }

    /// Approves an agent proposal (applying & committing onto current HEAD via `git commit`, undoable via Ctrl+Z).
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Refused`], or [`Error::Command`].
    pub fn proposal_approve(
        &self,
        id: u32,
        proposal_id: &str,
        message: Option<&str>,
        selected_paths: &[String],
    ) -> Result<Opened, Error> {
        let started = Instant::now();
        let label = self.exclusive(id, "Approve proposal", |open, git| {
            let prop = proposals::get_proposal(&open.repo, proposal_id)?;
            let paths: Vec<String> = if selected_paths.is_empty() {
                prop.files.clone()
            } else {
                selected_paths.to_vec()
            };
            let label = format!("Approve proposal {}", prop.short_commit);
            OpLog::for_repo(&open.repo).record_destructive(
                &open.repo,
                git,
                &label,
                &paths,
                || {
                    proposals::approve_proposal(
                        &open.repo,
                        git,
                        proposal_id,
                        message,
                        selected_paths,
                    )
                    .map(drop)
                },
            )?;
            Ok(label)
        })?;
        self.record_timing(&label, started);
        self.refresh(id)
    }

    /// Requests changes on a proposal with a review comment and returns the updated summary.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Refused`].
    pub fn proposal_request_changes(
        &self,
        id: u32,
        proposal_id: &str,
        comment: &str,
        path: Option<&str>,
    ) -> Result<ProposalSummary, Error> {
        self.exclusive(id, "Request changes", |open, _| {
            proposals::request_changes(&open.repo, proposal_id, comment, path)
        })
    }

    /// Rejects agent proposals in order, removes their hidden refs, and refreshes the graph.
    /// Stops at the first failure; the ones before it stay rejected.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Refused`], or [`Error::Command`].
    pub fn proposal_reject(
        &self,
        id: u32,
        proposal_ids: &[String],
        reason: Option<&str>,
    ) -> Result<Opened, Error> {
        let rejected = self.exclusive(id, "Reject proposals", |open, git| {
            proposal_ids.iter().try_for_each(|proposal_id| {
                proposals::reject_proposal(&open.repo, git, proposal_id, reason).map(drop)
            })
        });
        let opened = self.refresh(id)?;
        rejected
            .map(|()| opened)
            .inspect_err(|_| self.report_change(id))
    }

    /// Detects stacked branch chains (depth >= 2) rooted on trunk in repo `id`.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Read`].
    pub fn branch_stacks(&self, id: u32) -> Result<Vec<BranchStack>, Error> {
        let open = self.get(id)?;
        open.repo.branch_stacks()
    }

    /// Rebases a stacked branch chain ending at `top_branch` onto `onto` using `--update-refs` (undoable via Ctrl+Z).
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Refused`], or [`Error::Command`].
    pub fn restack(&self, id: u32, top_branch: &str, onto: &str) -> Result<Opened, Error> {
        let label = format!("Restack {top_branch} onto {onto}");
        self.write_destructive_with(
            id,
            &label,
            |repo, git| repo.restack_paths(git, top_branch, onto),
            |repo, git| repo.restack(git, top_branch, onto).map(drop),
        )
    }

    /// Returns the host PR / compare URL for `branch` targeting optional `base`.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Read`].
    pub fn pr_url_with_base(
        &self,
        id: u32,
        branch: &str,
        base: Option<&str>,
    ) -> Result<Option<String>, Error> {
        let open = self.get(id)?;
        open.repo.pr_url_with_base(branch, base)
    }

    /// Reaches repo `id`'s remote with the chosen git, without prompting.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Refused`] without a remote, or [`Error::Command`].
    pub fn check_remote(&self, id: u32) -> Result<crate::git_tools::RemoteCheck, Error> {
        let open = self.get(id)?;
        crate::git_tools::check_remote(&*self.git()?, open.repo.root())
    }

    /// Measures local Git LFS cache footprint and dry-run prunable objects in repo `id`.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Read`], or [`Error::Command`].
    pub fn lfs_cache_stats(&self, id: u32) -> Result<LfsCacheStats, Error> {
        let open = self.get(id)?;
        lfs::lfs_cache_stats(&*self.git()?, &open.repo)
    }

    /// What partial download `state` (else the saved one, else the build's scenes) would
    /// download in repo `id` (R10-B). Downloads the LFS-stored scenes and prefabs it has
    /// to read, into `.git/lfs` only.
    ///
    /// A newer plan for the same repo cancels this one, killing a download it runs.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Cancelled`] when a newer plan took over, or
    /// git-lfs's error.
    pub fn lfs_partial_plan(&self, id: u32, state: Option<PartialState>) -> Result<LfsPlan, Error> {
        self.lfs_plan_job(id, state, false)
    }

    fn lfs_plan_job(
        &self,
        id: u32,
        state: Option<PartialState>,
        background: bool,
    ) -> Result<LfsPlan, Error> {
        let repo = self.get(id)?.repo;
        let state = match state {
            Some(s) => s,
            None => partial_lfs::load_state(&repo)?.unwrap_or_else(PartialState::build),
        };
        let git = self.git()?;
        let mut spec = self.repo_job(id, JobSpec::new(JobKind::Lfs, "Plan LFS downloads"))?;
        spec.background = background;
        self.as_job(spec, |job| {
            job.start();
            let cancel = job.cancel_token().clone();
            if let Some(older) = lock(&self.lfs_plans).insert(id, cancel.clone()) {
                older.cancel();
            }
            let planned = partial_lfs::plan(&git, &repo, &state, &cancel);
            let mut plans = lock(&self.lfs_plans);
            if plans.get(&id).is_some_and(|c| c.same(&cancel)) {
                plans.remove(&id);
            }
            Ok(planned?.0)
        })
    }

    /// Makes repo `id` partial with `state`, or whole again with `None`: downloads what it
    /// needs and turns unneeded unmodified files back into pointers. Not in the op log:
    /// every file it touches can be downloaded again.
    ///
    /// # Errors
    /// [`Error::Refused`] while Unity is open and files would turn into pointers, or while
    /// another remote operation runs; [`Error::Cancelled`]; git's error.
    pub fn lfs_partial_apply(
        &self,
        id: u32,
        state: Option<PartialState>,
        mut on_progress: impl FnMut(Progress),
    ) -> Result<LfsPlan, Error> {
        let title = if state.is_some() {
            "Apply LFS downloads"
        } else {
            "Download every LFS file"
        };
        let plan = self.run_task(id, JobSpec::new(JobKind::Lfs, title), |job, cancel| {
            let mut on_progress = |p: Progress| {
                job.progress(&p);
                on_progress(p);
            };
            partial_lfs::apply(
                &*self.git()?,
                &self.get(id)?.repo,
                state.as_ref(),
                &|step| self.exclusive(id, title, |_, _| step()),
                &mut on_progress,
                cancel,
            )
        })?;
        lock(&self.lfs_follow).remove(&id);
        self.refresh(id)?;
        Ok(plan)
    }

    /// Saves `state` for partial repo `id` (`None`: the saved one, adopting your edits) and
    /// downloads what it wants that isn't here; only adds, so it runs with Unity open.
    /// Above `limit` bytes it downloads nothing and says what waits.
    ///
    /// # Errors
    /// [`Error::Refused`] while another remote operation runs; [`Error::Cancelled`]; git's error.
    pub fn lfs_partial_update(
        &self,
        id: u32,
        state: Option<PartialState>,
        limit: Option<u64>,
        mut on_progress: impl FnMut(Progress),
    ) -> Result<Followed, Error> {
        let title = "Download LFS files for your scenes";
        let followed = self.run_task(id, JobSpec::new(JobKind::Lfs, title), |job, cancel| {
            let mut on_progress = |p: Progress| {
                job.progress(&p);
                on_progress(p);
            };
            partial_lfs::update(
                &*self.git()?,
                &self.get(id)?.repo,
                state.as_ref(),
                limit,
                &|step| self.exclusive(id, title, |_, _| step()),
                &mut on_progress,
                cancel,
            )
        })?;
        lock(&self.lfs_follow).remove(&id);
        self.refresh(id)?;
        Ok(followed)
    }

    /// What following repo `id`'s scenes would download now, and the unfollowed scenes
    /// Unity has open (R17-B1, B2, B4). Plans only when HEAD, your edits, the open scenes
    /// or the saved state changed since the last check; adopts your edits into the state.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`]; as [`Session::lfs_partial_plan`].
    pub fn lfs_follow_check(&self, id: u32) -> Result<FollowCheck, Error> {
        let repo = self.get(id)?.repo;
        let Some(state) = partial_lfs::load_state(&repo)? else {
            return Ok(FollowCheck {
                ask_above: partial_lfs::ask_above(),
                ..FollowCheck::default()
            });
        };
        let git = self.git()?;
        let key = partial_lfs::follow_key(&git, &repo)?;
        if let Some((k, check)) = lock(&self.lfs_follow).get(&id)
            && *k == key
        {
            return Ok(check.clone());
        }
        let plan = self.lfs_plan_job(id, Some(state), true)?;
        let check = FollowCheck::of(&plan);
        let key = self.exclusive_background(id, "Follow LFS scenes", |open, git| {
            let changed = if let Some(mut disk_state) = partial_lfs::load_state(&open.repo)?
                && partial_lfs::adopt(&mut disk_state, &plan)
            {
                partial_lfs::save(&open.repo, &disk_state)?;
                true
            } else {
                false
            };
            if changed {
                partial_lfs::follow_key(git, &open.repo)
            } else {
                Ok(key.clone())
            }
        })?;
        lock(&self.lfs_follow).insert(id, (key, check.clone()));
        Ok(check)
    }

    /// Persists newly seen pack paths for partial repo `id` without re-planning.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or disk read/write errors.
    pub fn lfs_partial_save_seen(&self, id: u32, seen: &[String]) -> Result<(), Error> {
        let changed = self.exclusive(id, "Mark packs seen", |open, _| {
            partial_lfs::save_seen(&open.repo, seen)
        })?;
        if changed {
            lock(&self.lfs_follow).remove(&id);
        }
        Ok(())
    }

    /// Prunes unreferenced local Git LFS objects in repo `id` and returns updated cache stats.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Command`].
    pub fn lfs_prune(&self, id: u32) -> Result<LfsCacheStats, Error> {
        self.exclusive(id, "Prune the LFS cache", |open, git| {
            lfs::lfs_prune(git, &open.repo)
        })
    }

    /// Downloads one unhydrated LFS object (`oid`) into repo `id`'s local cache, serializing
    /// concurrent requests for the same `(id, oid)` without blocking unrelated operations.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Refused`], or [`Error::Command`].
    pub fn lfs_fetch_object(
        &self,
        id: u32,
        oid: &str,
        size: u64,
        path: Option<&str>,
    ) -> Result<bool, Error> {
        let open = self.get(id)?;
        let git = &self.git()?;
        let normalized = oid.trim().to_ascii_lowercase();
        let gate = {
            let mut map = lock(&self.lfs_fetches);
            Arc::clone(
                map.entry((id, normalized.clone()))
                    .or_insert_with(|| Arc::new(Mutex::new(()))),
            )
        };
        let _cleanup = FetchGateGuard {
            fetches: &self.lfs_fetches,
            key: (id, normalized.clone()),
            gate: Arc::clone(&gate),
        };
        let _guard = lock(&gate);
        lfs::lfs_fetch_object(git, &open.repo, &normalized, size, path)
    }

    /// Downloads one unhydrated LFS object (`oid`) under the repo's cancellable task slot,
    /// streaming byte progress to `on_progress`.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Refused`], [`Error::Cancelled`], or [`Error::Command`].
    pub fn lfs_fetch_object_with_progress(
        &self,
        id: u32,
        oid: &str,
        size: u64,
        path: Option<&str>,
        mut on_progress: impl FnMut(Progress),
    ) -> Result<bool, Error> {
        let open = self.get(id)?;
        let trimmed = oid.trim();
        let normalized = trimmed.to_ascii_lowercase();
        if lfs::lfs_is_hydrated(&open.repo, &normalized) {
            return Ok(false);
        }
        let git = &self.git()?;
        let gate = {
            let mut map = lock(&self.lfs_fetches);
            Arc::clone(
                map.entry((id, normalized.clone()))
                    .or_insert_with(|| Arc::new(Mutex::new(()))),
            )
        };
        let _cleanup = FetchGateGuard {
            fetches: &self.lfs_fetches,
            key: (id, normalized.clone()),
            gate: Arc::clone(&gate),
        };
        let _guard = lock(&gate);
        if lfs::lfs_is_hydrated(&open.repo, &normalized) {
            return Ok(false);
        }
        let spec = JobSpec::new(
            JobKind::Lfs,
            path.map_or_else(
                || "Download an LFS file".to_owned(),
                |p| format!("Download {p}"),
            ),
        );
        self.run_task(id, spec, |job, cancel| {
            let mut on_progress = |p: Progress| {
                job.progress(&p);
                on_progress(p);
            };
            lfs::lfs_fetch_object_with_progress(
                git,
                &open.repo,
                trimmed,
                size,
                path,
                &mut on_progress,
                cancel,
            )
        })
    }

    /// Downloads the LFS object `stored` (file `path` as git stores it) points to, when it
    /// is a pointer to an object up to the auto-fetch limit that isn't here yet.
    ///
    /// # Errors
    /// As [`Session::lfs_fetch_object`].
    fn fetch_pointed(&self, id: u32, repo: &Repo, path: &str, stored: &[u8]) -> Result<(), Error> {
        if let Some((oid, size)) = lfs::parse_lfs_pointer(stored)
            && size <= lfs::AUTO_FETCH_MAX_BYTES
            && !lfs::lfs_is_hydrated(repo, &oid)
            && repo.primary_remote_url().is_some()
        {
            self.lfs_fetch_object(id, &oid, size, Some(path))?;
        }
        Ok(())
    }

    /// `stored` (file `path` as git stores it) with its LFS object in place, downloaded
    /// first when it is up to the auto-fetch limit.
    ///
    /// # Errors
    /// As [`Session::lfs_fetch_object`]; [`Error::Refused`] when the object is bigger and
    /// not downloaded.
    fn resolve_stored(
        &self,
        id: u32,
        repo: &Repo,
        path: &str,
        stored: Vec<u8>,
    ) -> Result<Vec<u8>, Error> {
        self.fetch_pointed(id, repo, path, &stored)?;
        repo.lfs_resolve_with_fetch(None, path, stored, lfs::AUTO_FETCH_MAX_BYTES)
    }

    /// Reads and decodes image `path` at `version` for repo `id`; LFS objects up to the
    /// auto-fetch limit are fetched first.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Refused`], [`Error::Read`], or [`Error::Command`].
    pub fn image_bytes(
        &self,
        id: u32,
        path: &str,
        version: &crate::image::Version,
    ) -> Result<Vec<u8>, Error> {
        let repo = self.get(id)?.repo.clone();
        let stored = repo.stored_image(path, version)?;
        crate::image::decode_image(path, self.resolve_stored(id, &repo, path, stored)?)
    }

    /// Model `path` at `version`, LFS objects up to the auto-fetch limit fetched first
    /// when `fetch` allows (else one not downloaded is refused).
    ///
    /// # Errors
    /// As [`Repo::model_bytes`].
    pub fn model_bytes(
        &self,
        id: u32,
        path: &str,
        version: &crate::image::Version,
        fetch: bool,
    ) -> Result<Vec<u8>, Error> {
        if crate::model::model_kind(path).is_none() {
            return Err(Error::Refused(format!("{path} is not a 3D model")));
        }
        let repo = self.get(id)?.repo.clone();
        let stored = repo.file_at(path, version)?;
        let bytes = if fetch {
            self.resolve_stored(id, &repo, path, stored)?
        } else {
            repo.lfs_resolve_with_fetch(None, path, stored, 0)?
        };
        crate::model::served_model(path, bytes)
    }

    /// `path` at `version` as stored, LFS objects up to the auto-fetch limit fetched first.
    ///
    /// # Errors
    /// As [`Repo::file_bytes`].
    pub fn file_bytes(
        &self,
        id: u32,
        path: &str,
        version: &crate::image::Version,
    ) -> Result<Vec<u8>, Error> {
        let repo = self.get(id)?.repo.clone();
        let stored = repo.file_at(path, version)?;
        self.resolve_stored(id, &repo, path, stored)
    }

    /// See [`crate::font::read_font`]; LFS objects up to the auto-fetch limit are fetched first.
    ///
    /// # Errors
    /// As [`Session::file_bytes`], or when the file can't be read as a font.
    pub fn font_info(
        &self,
        id: u32,
        path: &str,
        version: &crate::image::Version,
        face: u32,
    ) -> Result<crate::font::FontInfo, Error> {
        let bytes = self.file_bytes(id, path, version)?;
        crate::font::read_font(&bytes, face).map_err(|e| Error::Refused(format!("{path}: {e}")))
    }

    /// See [`Repo::unity_asset_info`].
    ///
    /// # Errors
    /// As [`Repo::unity_asset_info`].
    pub fn unity_asset_info(
        &self,
        id: u32,
        path: &str,
        version: &crate::image::Version,
    ) -> Result<crate::preview::UnityAssetInfo, Error> {
        self.get(id)?.repo.unity_asset_info(path, version)
    }

    /// See [`Repo::file_stamp`].
    ///
    /// # Errors
    /// As [`Repo::file_stamp`].
    pub fn file_stamp(&self, id: u32, path: &str) -> Result<String, Error> {
        let open = self.get(id)?;
        let status = self.read_status_cached(id, &open, &open.repo, false)?;
        open.repo.file_stamp(path, &status)
    }

    /// Writes `path` at `version` to a read-only temp copy for opening in its default
    /// app; see [`crate::preview::write_open_copy`].
    ///
    /// # Errors
    /// As [`Session::file_bytes`], or when the copy can't be written.
    pub fn open_copy(
        &self,
        id: u32,
        path: &str,
        version: &crate::image::Version,
        label: &str,
    ) -> Result<std::path::PathBuf, Error> {
        let bytes = self.file_bytes(id, path, version)?;
        crate::preview::write_open_copy(path, label, &bytes)
    }

    /// Resolves the repo-relative path of `reference` referred to by model `near` at `version`.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Refused`] when not in that version, or [`Error::Read`].
    pub fn resolve_model_ref(
        &self,
        id: u32,
        near: &str,
        reference: &str,
        version: &crate::image::Version,
    ) -> Result<String, Error> {
        let repo = self.get(id)?.repo;
        repo.model_reference(near, reference, version)?
            .ok_or_else(|| Error::Refused(format!("{reference} is not in that version")))
    }

    /// The file model `near` refers to as `reference` at `version`, found by
    /// [`Repo::model_reference`]: images decoded as [`Session::image_bytes`]
    /// does, anything else (a glTF `.bin`) as [`Session::file_bytes`] reads it.
    ///
    /// # Errors
    /// [`Error::Refused`] when no such file is in that version; as [`Session::image_bytes`] otherwise.
    pub fn model_ref_bytes(
        &self,
        id: u32,
        near: &str,
        reference: &str,
        version: &crate::image::Version,
    ) -> Result<Vec<u8>, Error> {
        let path = self.resolve_model_ref(id, near, reference, version)?;
        if crate::image::image_type(&path).is_some() {
            return self.image_bytes(id, &path, version);
        }
        self.file_bytes(id, &path, version)
    }

    /// See [`Repo::model_info`]; without `fetch`, [`Repo::model_info_unfetched`].
    ///
    /// # Errors
    /// As [`Repo::model_info`].
    pub fn model_info(
        &self,
        id: u32,
        path: &str,
        version: &crate::image::Version,
        fetch: bool,
    ) -> Result<Arc<crate::model::ModelInfo>, Error> {
        let repo = self.get(id)?.repo.clone();
        if !fetch {
            return repo.model_info_unfetched(path, version);
        }
        let git = self.git().ok();
        repo.model_info(git.as_deref(), path, version)
    }

    /// Decodes sound file `path` at `version`; LFS objects up to the auto-fetch limit
    /// are fetched first.
    ///
    /// # Errors
    /// As [`Session::file_bytes`], or when the file can't be decoded.
    pub fn audio_info(
        &self,
        id: u32,
        path: &str,
        version: &crate::image::Version,
    ) -> Result<crate::audio::AudioInfo, Error> {
        let bytes = self.file_bytes(id, path, version)?;
        crate::audio::read_audio(bytes, extension(path))
            .map_err(|e| Error::Refused(format!("{path}: {e}")))
    }

    /// Codec, size, fps and bitrate of the MP4 / MOV at `path` and `version`; LFS
    /// objects up to the auto-fetch limit are fetched first.
    ///
    /// # Errors
    /// As [`Session::file_bytes`], or when the file isn't an MP4 / MOV.
    pub fn video_info(
        &self,
        id: u32,
        path: &str,
        version: &crate::image::Version,
    ) -> Result<crate::video::VideoInfo, Error> {
        let refused = |e: String| Error::Refused(format!("{path}: {e}"));
        let repo = self.get(id)?.repo.clone();
        // A file on disk is read by its boxes, never whole.
        if let Some(file) = repo.local_file(path, version)? {
            return crate::video::read_video_file(&file).map_err(refused);
        }
        let bytes = self.file_bytes(id, path, version)?;
        crate::video::read_video(&bytes).map_err(refused)
    }

    /// Sound file `path` at `version` decoded to WAV, for formats the webview can't play.
    ///
    /// # Errors
    /// As [`Session::audio_info`].
    pub fn audio_wav(
        &self,
        id: u32,
        path: &str,
        version: &crate::image::Version,
    ) -> Result<Vec<u8>, Error> {
        let bytes = self.file_bytes(id, path, version)?;
        crate::audio::to_wav(bytes, extension(path))
            .map_err(|e| Error::Refused(format!("{path}: {e}")))
    }

    /// See [`Repo::inline_mesh`]; LFS objects are fetched only with `fetch`.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or as [`Repo::inline_mesh`].
    pub fn inline_mesh(
        &self,
        id: u32,
        path: &str,
        version: &crate::image::Version,
        mesh: &str,
        fetch: bool,
    ) -> Result<Vec<u8>, Error> {
        let repo = self.get(id)?.repo.clone();
        let git = self.git().ok().filter(|_| fetch);
        repo.inline_mesh(git.as_deref(), path, version, mesh)
    }

    /// See [`Repo::inline_meshes`]; LFS objects are fetched only with `fetch`.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or as [`Repo::inline_meshes`].
    pub fn inline_meshes(
        &self,
        id: u32,
        path: &str,
        version: &crate::image::Version,
        meshes: &[&str],
        fetch: bool,
    ) -> Result<Vec<u8>, Error> {
        let repo = self.get(id)?.repo.clone();
        let git = self.git().ok().filter(|_| fetch);
        repo.inline_meshes(git.as_deref(), path, version, meshes)
    }

    /// See [`Repo::clip_curves`].
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or as [`Repo::clip_curves`].
    pub fn clip_curves(
        &self,
        id: u32,
        path: &str,
        before: Option<&crate::image::Version>,
        after: &crate::image::Version,
    ) -> Result<crate::model::ClipCurves, Error> {
        let repo = self.get(id)?.repo.clone();
        repo.clip_curves(self.git().ok().as_deref(), path, before, after)
    }

    /// See [`Repo::clip_users`].
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or as [`Repo::clip_users`].
    pub fn clip_users(
        &self,
        id: u32,
        path: &str,
        version: &crate::image::Version,
    ) -> Result<Vec<String>, Error> {
        let repo = self.get(id)?.repo.clone();
        repo.clip_users(&*self.git()?, path, version)
    }

    /// See [`Repo::sprite_sheet`].
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or as [`Repo::sprite_sheet`].
    pub fn sprite_sheet(
        &self,
        id: u32,
        texture: &str,
        before: Option<&crate::image::Version>,
        after: &crate::image::Version,
    ) -> Result<crate::model::SpriteSheet, Error> {
        self.get(id)?.repo.sprite_sheet(texture, before, after)
    }

    /// See [`Repo::data_tables`].
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or as [`Repo::data_tables`].
    pub fn data_tables(
        &self,
        id: u32,
        path: &str,
        before: Option<&crate::image::Version>,
        after: &crate::image::Version,
    ) -> Result<crate::model::DataTables, Error> {
        let repo = self.get(id)?.repo.clone();
        repo.data_tables(self.git().ok().as_deref(), path, before, after)
    }

    /// See [`Repo::material_view`].
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or as [`Repo::material_view`].
    pub fn material_view(
        &self,
        id: u32,
        path: &str,
        version: &crate::image::Version,
    ) -> Result<crate::model::MaterialView, Error> {
        let repo = self.get(id)?.repo.clone();
        repo.material_view(self.git().ok().as_deref(), path, version)
    }

    /// See [`Repo::material_users`].
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or as [`Repo::material_users`].
    pub fn material_users(
        &self,
        id: u32,
        path: &str,
        version: &crate::image::Version,
    ) -> Result<Vec<String>, Error> {
        let repo = self.get(id)?.repo.clone();
        repo.material_users(&*self.git()?, path, version)
    }

    /// Detects available local AI CLIs and env key presence (never reads key values).
    #[must_use]
    pub fn ai_providers(&self) -> AiProviderStatus {
        ai::detect_ai_providers()
    }

    /// Drafts a commit message from staged changes using an available local AI CLI.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Refused`], or [`Error::Command`].
    pub fn ai_draft_commit_message(
        &self,
        id: u32,
        provider: Option<&str>,
    ) -> Result<String, Error> {
        let open = self.get(id)?;
        ai::draft_commit_message(&*self.git()?, &open.repo, provider)
    }

    /// Writes agent instructions (`claude`, `codex`, `cursor`, `generic`) into repo `id`.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Read`].
    pub fn agent_setup(&self, id: u32, target: &str, with_hooks: bool) -> Result<String, Error> {
        self.exclusive(id, "Set up coding agent", |open, _| {
            let root = open.repo.root();
            let rel = proposals::write_agent_setup(root, target)?;
            if with_hooks && target == "claude" {
                let hook_rel = proposals::write_claude_stop_hook(root)?;
                return Ok(format!("{rel} + {hook_rel}"));
            }
            Ok(rel)
        })
    }

    /// Returns recent local operation timings, newest first (capped at 50).
    #[must_use]
    pub fn recent_timings(&self) -> Vec<TimingSample> {
        lock(&self.timings).iter().rev().cloned().collect()
    }

    /// Commits still reachable from `upstream` that are no longer ancestors of `HEAD` after a rewrite.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Read`].
    pub fn stale_origin_commits(&self, id: u32, upstream: &str) -> Result<Vec<String>, Error> {
        let open = self.get(id)?;
        open.repo.commits_only_in(upstream, "HEAD", 200)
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

    /// Lists linked git worktrees attached to repo `id` (with dirty file counts).
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Read`].
    pub fn worktrees_list(&self, id: u32) -> Result<Vec<WorktreeInfo>, Error> {
        let open = self.get(id)?;
        let status = self.read_status_cached(id, &open, &open.repo, false)?;
        proposals::list_worktrees(&open.repo, status.entries.len())
    }

    /// Captures uncommitted edits in linked `worktree_path` into a proposal on repo `id` and refreshes the graph.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Refused`], or [`Error::Command`].
    pub fn propose_from_worktree(
        &self,
        id: u32,
        worktree_path: &Path,
        message: &str,
        why: Option<&str>,
        agent: Option<&str>,
    ) -> Result<ProposalSummary, Error> {
        let summary = self.exclusive(id, "Propose from worktree", |open, git| {
            proposals::propose_from_worktree(&open.repo, git, worktree_path, message, why, agent)
        })?;
        self.refresh(id)?;
        Ok(summary)
    }

    fn record_timing(&self, op: &str, started: Instant) {
        let elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let at = i64::try_from(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0),
        )
        .unwrap_or(0);
        let mut timings = lock(&self.timings);
        if timings.len() >= MAX_TIMING_SAMPLES {
            timings.pop_front();
        }
        timings.push_back(TimingSample {
            op: op.to_owned(),
            elapsed_ms,
            at,
        });
    }

    /// Runs `f` as the only write on repo `id`, with its watcher paused, as a
    /// write job called `title` (or part of the job this thread already runs).
    fn exclusive<T>(
        &self,
        id: u32,
        title: &str,
        f: impl FnOnce(&OpenRepo, &GitCli) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.exclusive_paths(id, title, |open, git| Ok((f(open, git)?, Vec::new())))
    }

    fn exclusive_paths<T>(
        &self,
        id: u32,
        title: &str,
        f: impl FnOnce(&OpenRepo, &GitCli) -> Result<(T, Vec<String>), Error>,
    ) -> Result<T, Error> {
        self.exclusive_job(id, title, false, f)
    }

    /// As [`Session::exclusive`], for work nobody asked for (a background job).
    fn exclusive_background<T>(
        &self,
        id: u32,
        title: &str,
        f: impl FnOnce(&OpenRepo, &GitCli) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.exclusive_job(id, title, true, |open, git| Ok((f(open, git)?, Vec::new())))
    }

    fn exclusive_job<T>(
        &self,
        id: u32,
        title: &str,
        background: bool,
        f: impl FnOnce(&OpenRepo, &GitCli) -> Result<(T, Vec<String>), Error>,
    ) -> Result<T, Error> {
        if jobs::current().is_some() {
            return self.exclusive_inner(id, f);
        }
        let kind = if background {
            JobKind::Maintenance
        } else {
            JobKind::Write
        };
        let mut spec = self.repo_job(id, JobSpec::new(kind, title).uncancellable())?;
        spec.background = background;
        self.as_job(spec, |job| {
            job.start();
            self.exclusive_inner(id, f)
        })
    }

    fn exclusive_inner<T>(
        &self,
        id: u32,
        f: impl FnOnce(&OpenRepo, &GitCli) -> Result<(T, Vec<String>), Error>,
    ) -> Result<T, Error> {
        let locks = self.get(id)?.locks;
        let git = self.git()?;
        let _one_writer = lock(&locks.writing);
        let open = self.get(id)?;
        let (dirty, _paused) = {
            let watchers = self.watchers();
            let watcher = watchers.get(&id);
            (
                watcher.map(RepoWatcher::dirty),
                watcher.map(RepoWatcher::pause),
            )
        };
        let key_before = status_key(&open.repo);
        let prev_cache = if let Some(d) = &dirty {
            lock(&open.status_cache).clone().filter(|c| {
                c.head == key_before.head
                    && c.head_name == key_before.head_name
                    && c.index_stamp == key_before.index_stamp
                    && lock(d).changes_since(c.epoch) == WatchDelta::Unchanged
            })
        } else {
            None
        };
        let (mut invalidate, enter_epoch) =
            InvalidateOnDrop::new(&open.status_cache, dirty.clone());
        let (value, mut touched) = f(&open, &git).inspect_err(|_| {
            // git moved something before failing: the view has to look. Changed files
            // are reported by the watcher itself.
            if status_key(&open.repo) != key_before {
                self.report_change(id);
            }
        })?;
        if let (Some(mut cached), Some(dirty_arc)) = (prev_cache, dirty)
            && !touched.is_empty()
            && let Some(seen_epoch) = add_edits_since(&mut touched, &dirty_arc, enter_epoch)
            && touched.len() <= watch::MAX_PATCH_PATHS
            && touched.iter().all(|p| watch::is_incremental_path(p))
        {
            open.repo.invalidate_index_cache();
            let key_after = status_key(&open.repo);
            if key_after.head == cached.head
                && key_after.head_name == cached.head_name
                && let Ok((fresh, has_stale_stats)) = open.repo.status_entries_of_checked(&touched)
            {
                patch_status_entries(&mut cached.status.entries, &touched, fresh);
                let mut d = lock(&dirty_arc);
                if d.epoch() == seen_epoch {
                    let exit_epoch = d.mark_full();
                    drop(d);
                    cached.epoch = exit_epoch;
                    cached.index_stamp = key_after.index_stamp;
                    *lock(&open.status_cache) = Some(cached);
                    invalidate.disarm();
                    if has_stale_stats {
                        self.maybe_refresh_index_stats(
                            id,
                            &open,
                            dirty_arc,
                            exit_epoch,
                            key_after.head,
                            key_after.head_name,
                        );
                    }
                }
            }
        }
        Ok(value)
    }

    /// The git CLI, located on first use from the Settings choice.
    ///
    /// # Errors
    /// [`Error::Git`] when the chosen git is missing or too old.
    pub fn git(&self) -> Result<Arc<GitCli>, Error> {
        if let Some(cli) = self
            .git
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
        {
            return Ok(Arc::clone(cli));
        }
        let cli = Arc::new(GitCli::new(&git::locate()?));
        Ok(Arc::clone(
            self.git
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get_or_insert(cli),
        ))
    }

    /// Saves `choice` and makes every later command run the git it names.
    ///
    /// # Errors
    /// [`Error::Git`] when that git is missing or too old (nothing changes then);
    /// [`Error::Refused`] when the choice can't be saved.
    pub fn set_git_choice(&self, choice: &git::GitChoice) -> Result<git::GitInfo, Error> {
        let info = git::locate_choice(choice)?;
        choice
            .save()
            .map_err(|e| Error::Refused(format!("Could not save the git choice: {e}")))?;
        *self
            .git
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(Arc::new(GitCli::new(&info)));
        Ok(info)
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<u32, OpenRepo>> {
        lock(&self.open)
    }

    fn watchers(&self) -> MutexGuard<'_, HashMap<u32, RepoWatcher>> {
        lock(&self.watchers)
    }

    /// Tells the view of repo `id` to read it again, as after an outside change.
    fn report_change(&self, id: u32) {
        if let Some(watcher) = self.watchers().get(&id) {
            watcher.report();
        }
    }

    fn pause_refs(&self, id: u32) -> Option<PausedRefs> {
        self.watchers().get(&id).map(RepoWatcher::pause_refs)
    }
}

struct FetchGateGuard<'a> {
    fetches: &'a FetchLocks,
    key: (u32, String),
    gate: Arc<Mutex<()>>,
}

impl Drop for FetchGateGuard<'_> {
    fn drop(&mut self) {
        let mut map = lock(self.fetches);
        if let Some(cur) = map.get(&self.key)
            && Arc::ptr_eq(cur, &self.gate)
            && Arc::strong_count(&self.gate) == 2
        {
            map.remove(&self.key);
        }
    }
}

/// `paths` and the `.meta` partner of each (or the asset of a `.meta`): all
/// [`unity::expand_meta_pairs`] needs the status of.
fn with_meta_partners(paths: &[String]) -> Vec<String> {
    let mut out = Vec::with_capacity(paths.len() * 2);
    for p in paths {
        out.push(p.clone());
        if let Some(twin) = unity::meta_twin(p) {
            out.push(twin);
        }
    }
    out
}

fn label_paths_meta(
    verb: &str,
    original: &[String],
    expanded: &[String],
    paired: &[String],
) -> String {
    if paired.is_empty() {
        return label_paths(verb, original);
    }
    if original.len() == 1 && paired.len() == 1 {
        format!("{verb} {} + {}", original[0], paired[0])
    } else {
        format!("{verb} {} files (+ .meta)", expanded.len())
    }
}

fn extension(path: &str) -> &str {
    path.rsplit_once('.').map_or("", |(_, e)| e)
}

/// Builds a Unity repo's GUID index in the background, so the first 3D preview
/// or structural diff doesn't wait for it.
fn warm_guid_index(jobs: &Jobs, repo: &Arc<repo::Repo>) {
    if crate::unity::find_unity_root(repo.root()).is_none() {
        return;
    }
    background_job(jobs, repo, "Index Unity GUIDs", |repo| {
        unity_yaml::repo_guid_index(repo);
    });
}

fn prune_disk_cache(jobs: &Jobs, repo: &Arc<repo::Repo>) {
    background_job(jobs, repo, "Prune the preview cache", |repo| {
        crate::disk_cache::DiskCache::new(repo).prune(crate::disk_cache::BUDGET);
    });
}

/// Runs `work` on its own thread as background job `title` on `repo`.
fn background_job(
    jobs: &Jobs,
    repo: &Arc<repo::Repo>,
    title: &str,
    work: impl FnOnce(&repo::Repo) + Send + 'static,
) {
    let job = jobs.add(
        JobSpec::new(JobKind::Maintenance, title)
            .root(repo.root())
            .background()
            .uncancellable(),
    );
    let repo = repo.clone();
    std::thread::spawn(move || {
        job.start();
        {
            let _current = jobs::enter(job.handle());
            work(&repo);
        }
        job.finish(&Ok::<(), Error>(()));
    });
}

/// Progress emitted per completed repository during [`Session::fetch_paths`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FetchManyUpdate {
    pub done: usize,
    pub total: usize,
    pub path: String,
    pub error: Option<String>,
}

struct FetchRootGuard<'a> {
    active: &'a Mutex<HashSet<PathBuf>>,
    root: PathBuf,
}

impl Drop for FetchRootGuard<'_> {
    fn drop(&mut self) {
        lock(self.active).remove(&self.root);
    }
}

fn opened(id: u32, open: &OpenRepo) -> Opened {
    Opened {
        id,
        root: open.repo.root().to_owned(),
        rows: open.graph.len(),
        graph_version: open.graph_version,
        graph_order: open.graph.order(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_graph_order_returns_only_changed_repos_and_close_cancels_active_task() {
        let session = Session::default();
        let repo = crate::testing::TestRepo::init();
        repo.write("a.txt", "a\n").commit_all("init");
        let o = session.open(repo.path()).unwrap();
        assert_eq!(o.graph_order, GraphOrder::Date);

        assert_eq!(session.set_graph_order(GraphOrder::Date), Vec::<u32>::new());
        assert_eq!(session.set_graph_order(GraphOrder::Ancestor), vec![o.id]);

        let (_slot, cancel) = session.start_task(o.id, Slot::Now).unwrap();
        assert!(!cancel.is_cancelled());
        session.close(o.id).unwrap();
        assert!(cancel.is_cancelled());
    }

    fn net(title: &str) -> JobSpec {
        JobSpec::new(JobKind::Fetch, title)
    }

    fn open_repos(session: &Session, n: usize) -> (Vec<crate::testing::TestRepo>, Vec<u32>) {
        let repos: Vec<_> = (0..n)
            .map(|_| {
                let r = crate::testing::TestRepo::init();
                r.write("a.txt", "a\n").commit_all("init");
                r
            })
            .collect();
        let ids = repos
            .iter()
            .map(|r| session.open(r.path()).unwrap().id)
            .collect();
        (repos, ids)
    }

    /// Waits until job `id` is queued with `reason`.
    fn wait_for(session: &Session, id: JobId, reason: &str) {
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            let job = session.jobs.list().into_iter().find(|j| j.id == id);
            if job.as_ref().and_then(|j| j.waiting.as_deref()) == Some(reason) {
                return;
            }
            assert!(Instant::now() < until, "never waited {reason:?}: {job:?}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn a_second_task_on_a_repo_queues_behind_the_first() {
        let session = Session::default();
        let (_repos, ids) = open_repos(&session, 1);
        let first = session.jobs.add(net("Pull origin/main"));
        let (slot, _) = session.start_task(ids[0], Slot::Queue(&first)).unwrap();
        assert_eq!(first.state(), JobState::Running);
        let second = session.jobs.add(net("Push main"));
        std::thread::scope(|s| {
            let waiting = s.spawn(|| session.start_task(ids[0], Slot::Queue(&second)).map(drop));
            wait_for(&session, second.id(), "after Pull origin/main");
            assert_eq!(second.state(), JobState::Queued);
            drop(slot);
            first.finish(&Ok::<(), Error>(()));
            waiting.join().unwrap().unwrap();
        });
        assert_eq!(second.state(), JobState::Running);
        second.finish(&Ok::<(), Error>(()));
    }

    #[test]
    fn a_queued_task_waits_for_the_one_ahead_to_end_after_its_slot_is_freed() {
        let session = Session::default();
        let (_repos, ids) = open_repos(&session, 1);
        let first = session.jobs.add(net("Fetch"));
        let (slot, _) = session.start_task(ids[0], Slot::Queue(&first)).unwrap();
        let second = session.jobs.add(net("Fetch"));
        std::thread::scope(|s| {
            let waiting = s.spawn(|| session.start_task(ids[0], Slot::Queue(&second)).map(drop));
            wait_for(&session, second.id(), "after Fetch");
            drop(slot);
            std::thread::sleep(Duration::from_millis(200));
            assert_eq!(
                second.state(),
                JobState::Queued,
                "started before Fetch ended"
            );
            first.finish(&Err::<(), _>(Error::Cancelled));
            assert!(matches!(waiting.join().unwrap(), Err(Error::Cancelled)));
        });
        second.finish(&Err::<(), _>(Error::Cancelled));
    }

    #[test]
    fn a_queued_task_is_skipped_when_the_one_ahead_fails() {
        let session = Session::default();
        let (_repos, ids) = open_repos(&session, 1);
        let first = session.jobs.add(net("Pull origin/main"));
        let (slot, _) = session.start_task(ids[0], Slot::Queue(&first)).unwrap();
        let second = session.jobs.add(net("Push main"));
        let second_id = second.id();
        std::thread::scope(|s| {
            let waiting = s.spawn(|| session.start_task(ids[0], Slot::Queue(&second)).map(drop));
            wait_for(&session, second_id, "after Pull origin/main");
            first.finish(&Err::<(), _>(Error::Refused("rejected".into())));
            assert!(matches!(waiting.join().unwrap(), Err(Error::Cancelled)));
            drop(slot);
        });
        second.finish(&Err::<(), _>(Error::Cancelled));
        let job = session.jobs.detail(second_id).unwrap().job;
        assert_eq!(job.state, JobState::Cancelled);
        assert_eq!(
            job.error.as_deref(),
            Some("Skipped: Pull origin/main didn't finish")
        );
    }

    #[test]
    fn only_three_network_jobs_run_at_once() {
        let session = Session::default();
        let (_repos, ids) = open_repos(&session, PARALLEL_NETWORK + 1);
        let runs: Vec<_> = (0..PARALLEL_NETWORK)
            .map(|i| session.jobs.add(net(&format!("Fetch {i}"))))
            .collect();
        let mut slots: Vec<_> = runs
            .iter()
            .zip(&ids)
            .map(|(run, &id)| session.start_task(id, Slot::Queue(run)).unwrap().0)
            .collect();
        let last = session.jobs.add(net("Fetch last"));
        std::thread::scope(|s| {
            let waiting = s.spawn(|| {
                session
                    .start_task(ids[PARALLEL_NETWORK], Slot::Queue(&last))
                    .map(drop)
            });
            wait_for(&session, last.id(), "waiting for a slot");
            slots.pop();
            waiting.join().unwrap().unwrap();
        });
        assert_eq!(last.state(), JobState::Running);
        drop(slots);
        for run in runs {
            run.finish(&Ok::<(), Error>(()));
        }
        last.finish(&Ok::<(), Error>(()));
    }

    #[test]
    fn background_tasks_give_way_and_are_refused_while_others_wait() {
        let session = Session::default();
        let (_repos, ids) = open_repos(&session, 1);
        let (bg_slot, bg_cancel) = session.start_task(ids[0], Slot::Background).unwrap();
        let mine = session.jobs.add(net("Fetch"));
        let mine_slot = std::thread::scope(|s| {
            let waiting = s.spawn(|| session.start_task(ids[0], Slot::Queue(&mine)).map(|r| r.0));
            let until = Instant::now() + Duration::from_secs(10);
            while !bg_cancel.is_cancelled() {
                assert!(
                    Instant::now() < until,
                    "the background task was never cancelled"
                );
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(session.start_task(ids[0], Slot::Background).is_err());
            drop(bg_slot);
            waiting.join().unwrap().unwrap()
        });
        assert!(session.start_task(ids[0], Slot::Background).is_err());
        drop(mine_slot);
        assert!(session.start_task(ids[0], Slot::Background).is_ok());
        mine.finish(&Ok::<(), Error>(()));
    }

    #[test]
    fn cancelling_a_queued_job_takes_it_out_of_the_queue() {
        let session = Session::default();
        let (_repos, ids) = open_repos(&session, 1);
        let first = session.jobs.add(net("Fetch"));
        let (_slot, _) = session.start_task(ids[0], Slot::Queue(&first)).unwrap();
        let second = session.jobs.add(net("Push main"));
        std::thread::scope(|s| {
            let waiting = s.spawn(|| session.start_task(ids[0], Slot::Queue(&second)).map(drop));
            wait_for(&session, second.id(), "after Fetch");
            assert!(session.jobs.cancel(second.id()));
            assert!(matches!(waiting.join().unwrap(), Err(Error::Cancelled)));
        });
        assert!(lock(&session.tasks).queue.is_empty());
        first.finish(&Ok::<(), Error>(()));
        second.finish(&Err::<(), _>(Error::Cancelled));
    }

    #[test]
    fn every_write_is_a_job_named_after_its_action_with_git_in_its_log() {
        let session = Session::default();
        let (repos, ids) = open_repos(&session, 1);
        repos[0].write("b.txt", "b\n");
        session.stage(ids[0], &["b.txt".to_owned()]).unwrap();
        let job = session
            .jobs
            .list()
            .into_iter()
            .find(|j| j.kind == JobKind::Write)
            .expect("a write job");
        assert_eq!(job.title, label_paths("Stage", &["b.txt".to_owned()]));
        assert_eq!(
            (job.state, job.repo, job.cancellable),
            (JobState::Done, Some(ids[0]), false)
        );
        let log = session.jobs.detail(job.id).unwrap().log;
        assert!(
            log.iter()
                .any(|l| l.kind == jobs::LogKind::Command && l.text.starts_with("git ")),
            "{log:?}"
        );
    }

    #[test]
    fn a_fetch_is_a_job_with_its_steps_and_git_output() {
        let session = Session::default();
        let upstream = crate::testing::TestRepo::init();
        upstream.write("a.txt", "a\n").commit_all("init");
        let (repos, ids) = open_repos(&session, 1);
        repos[0].git(&[
            "remote",
            "add",
            "origin",
            &upstream.path().display().to_string(),
        ]);
        session.fetch(ids[0], false, |_| {}).unwrap();
        let job = session
            .jobs
            .list()
            .into_iter()
            .find(|j| j.kind == JobKind::Fetch)
            .expect("a fetch job");
        assert_eq!(job.state, JobState::Done);
        let steps: Vec<_> = job
            .steps
            .iter()
            .map(|s| (s.name.as_str(), s.state))
            .collect();
        assert_eq!(
            steps,
            [
                ("Fetch", jobs::StepState::Done),
                ("Update view", jobs::StepState::Done)
            ]
        );
        let log = session.jobs.detail(job.id).unwrap().log;
        assert!(
            log.iter()
                .any(|l| l.text.starts_with("git ") && l.text.contains("fetch")),
            "{log:?}"
        );
    }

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

        if cfg!(windows) {
            assert!(path_matches_scope("Assets/Sub/File.cs", "assets/sub"));
            assert!(path_matches_scope("Assets/File.cs", "assets/file.cs"));
        }
        assert!(!path_matches_scope("assets2/File.cs", "assets"));
    }

    #[test]
    fn a_newer_plan_preview_stops_the_one_before() {
        let repo = crate::testing::TestRepo::init();
        repo.write("a.txt", "1\n").commit_all("one");
        repo.write("a.txt", "2\n").commit_all("two");
        let session = Session::default();
        let id = session.open(repo.path()).unwrap().id;
        let plan = session.history_plan(id, "HEAD").unwrap();
        let steps = [Step {
            id: plan.commits[0].id.clone(),
            action: Action::Reword,
            message: None,
        }];
        let older = Cancel::default();
        lock(&session.predictions).insert(id, older.clone());
        session
            .plan_preview(id, &plan.base, &plan.base, &steps)
            .unwrap();
        assert!(older.is_cancelled());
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
        let kept = lock(&open.status_cache).clone().unwrap().status;
        assert_eq!(kept, open.repo.status().unwrap());
        assert_eq!(kept, session.repo_status(dirty.id).unwrap());
    }

    #[test]
    fn the_library_takes_an_open_tabs_status_instead_of_scanning() {
        let repos = [(); 2].map(|()| crate::testing::TestRepo::init());
        for repo in &repos {
            repo.write("a.txt", "1\n").commit_all("init");
        }
        let dir = tempfile::tempdir().unwrap();
        let library = crate::library::LibraryStore::load(dir.path().join("l.json")).unwrap();
        let session = Session::default();
        let watched = session.open_watched(repos[0].path(), |_| {}).unwrap().id;
        session.open(repos[1].path()).unwrap();
        let paths = repos
            .each_ref()
            .map(|r| r.path().to_string_lossy().into_owned());
        let dirty = || {
            let summaries = session.library_summaries(&library, &paths).unwrap();
            summaries.iter().map(|s| s.dirty_count).collect::<Vec<_>>()
        };
        assert_eq!(dirty(), [0, 0]);

        // Only the tab's kept status knows of this one.
        let open = session.get(watched).unwrap();
        lock(&open.status_cache)
            .as_mut()
            .unwrap()
            .status
            .entries
            .push(crate::repo::Entry {
                path: "kept.txt".into(),
                kind: crate::repo::EntryKind::Untracked,
                index: None,
                worktree: None,
                lfs: false,
            });
        repos[1].write("b.txt", "2\n");
        assert_eq!(dirty(), [1, 1]);
    }

    #[test]
    fn watched_read_status_and_exclusive_paths_patch_incrementally() {
        let session = Session::default();
        let repo = crate::testing::TestRepo::init();
        repo.write("a.txt", "1\n");
        repo.write("sub/b.txt", "2\n");
        repo.commit_all("init");

        let opened = session.open_watched(repo.path(), |_| {}).unwrap();
        let dirty = session.watchers().get(&opened.id).unwrap().dirty();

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
        let cached_epoch = lock(&session.get(opened.id).unwrap().status_cache)
            .as_ref()
            .unwrap()
            .epoch;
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
