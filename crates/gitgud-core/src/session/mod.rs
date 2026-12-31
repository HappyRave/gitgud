mod branches;
mod changes;
mod compare;
mod extras;
mod history;
mod keeper;
mod lfs;
mod library;
mod merge;
mod network;
mod previews;
mod proposals;
mod settings;
mod slot;
mod status;
mod tasks;
mod upkeep;
mod write;

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, RwLock};
use std::time::Instant;

use serde::Serialize;

use crate::cli::GitCli;
use crate::config;
use crate::git;
use crate::graph::{Graph, GraphOrder, Row};
use crate::jobs::Jobs;
use crate::oplog::OpLog;
use crate::paths::folder_key;
use crate::repo::{self, Error, Repo, Status};
use crate::repo_state::RepoState;
use crate::sync::lock;
use crate::watch::{RepoWatcher, WatchDirty};

use keeper::Shown;
use slot::RepoSlot;
use status::{FileStamp, file_stamp};
use tasks::Tasks;

pub use extras::{RepoRefsExtras, RepoStatusExtras};
pub use history::{PlanPreview, Reverted};
pub use keeper::{Keeper, News, Pace};
pub use library::FetchManyProgress;
pub use merge::Remerged;
pub use network::{PullResult, PushResult};
pub use previews::{FileRange, WarmSide};
pub use slot::OpenRepo;
pub use tasks::PARALLEL_NETWORK;

/// Local operation timing sample for diagnostics (no external telemetry).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct TimingSample {
    pub op: String,
    pub elapsed_ms: u64,
    pub at: i64,
}

const MAX_TIMING_SAMPLES: usize = 50;

/// Told the id of a watched repo that changed.
type OnChange = Box<dyn Fn(u32) + Send>;

/// The repositories the app has open, by id, and the git CLI it writes with.
#[derive(Default)]
pub struct Session {
    next_id: AtomicU32,
    /// Numbers each [`RepoState`] read.
    state_reads: AtomicU32,
    open: Mutex<HashMap<u32, OpenRepo>>,
    /// The repo on screen: its keeper works, the others' rest.
    shown: Mutex<Option<Shown>>,
    /// The running network task of each repo root, so it can be cancelled, and
    /// the network jobs waiting for their repo or a slot.
    tasks: Mutex<Tasks>,
    tasks_cv: Condvar,
    /// Every job gitgud runs: network, writes, background work.
    jobs: Jobs,
    /// Repo roots currently being fetched by `fetch_paths`, preventing duplicate concurrent fetches.
    active_fetches: Mutex<HashSet<PathBuf>>,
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

fn config_stamp(repo: &Repo) -> FileStamp {
    file_stamp(&repo.gix().common_dir().join("config"))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Opened {
    pub id: u32,
    pub root: PathBuf,
    /// Graph rows, the working-copy row included.
    pub rows: usize,
    /// Bumped each time the graph is rebuilt, so views know to refetch rows.
    pub graph_version: u32,
    pub graph_order: GraphOrder,
    /// The working copy and any stopped operation; `None` when only refs were read again.
    pub state: Option<RepoState>,
    /// A refresh saw refs or the repo's config move since the one before.
    pub refs_moved: bool,
}

fn opened(id: u32, open: &OpenRepo) -> Opened {
    Opened {
        id,
        root: open.repo.root().to_owned(),
        rows: open.graph.len(),
        graph_version: open.graph_version,
        graph_order: open.graph.order(),
        state: None,
        refs_moved: false,
    }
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

    /// Opens the repository containing `path` without waiting for its files: the state says
    /// `status_pending` until the first [`Session::refresh`], and `wip` guesses whether the
    /// graph has a working-copy row until then. Calls `on_change` with the repo's id after
    /// outside changes to the work tree or refs, debounced. Changes made through
    /// [`Session::write`] are not reported.
    ///
    /// # Errors
    /// See [`repo::open`] and [`Graph::build`]; [`Error::Read`] when the watch can't be set up.
    pub fn open_tab(
        &self,
        path: impl AsRef<Path>,
        wip: bool,
        on_change: impl Fn(u32) + Send + 'static,
    ) -> Result<Opened, Error> {
        self.open_with(path.as_ref(), Some((wip, Box::new(on_change))))
    }

    /// As [`Session::open_tab`], with the files read, for tests.
    ///
    /// # Errors
    /// As [`Session::open_tab`] and [`Session::refresh`].
    #[cfg(any(test, feature = "test-util"))]
    pub fn open_watched(
        &self,
        path: impl AsRef<Path>,
        on_change: impl Fn(u32) + Send + 'static,
    ) -> Result<Opened, Error> {
        let id = self.open_tab(path, false, on_change)?.id;
        self.refresh(id)
    }

    fn open_with(&self, path: &Path, watched: Option<(bool, OnChange)>) -> Result<Opened, Error> {
        let started = Instant::now();
        let repo = self.reuse_or_open(path)?;
        let log = OpLog::for_repo(&repo);
        if log.is_pending()
            && let Err(e) = self.git().and_then(|git| log.recover(&repo, &git))
        {
            // The next write tries again before it does anything.
            eprintln!("gitgud: can't record an interrupted action yet: {e}");
        }
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let root_key = folder_key(repo.root());
        let folder = self
            .lock()
            .values()
            .find(|o| o.slot.root_key == root_key)
            .map(|o| o.slot.folder.clone())
            .unwrap_or_default();
        let slot = RepoSlot::new(root_key, folder.clone());
        let (wip, on_change) = match watched {
            Some((wip, on_change)) => (wip, Some(on_change)),
            None => (repo.is_dirty()?, None),
        };
        let status_pending = on_change.is_some();
        let dirty: Arc<OnceLock<Arc<Mutex<WatchDirty>>>> = Arc::default();
        let (graph, watched) = std::thread::scope(|s| {
            let watcher = on_change.map(|on_change| {
                let repo = repo.clone();
                let seen = dirty.clone();
                s.spawn(move || {
                    RepoWatcher::start_paused(repo, move || {
                        if let Some(current) = lock(&folder.live).upgrade() {
                            // Only looked at: the refresh that follows takes it, for its own repo.
                            let moved = seen.get().is_none_or(|d| lock(d).metas_moved());
                            crate::caches::invalidate_worktree_caches(&current, moved);
                        }
                        on_change(id);
                    })
                })
            });
            let graph = Graph::build(&repo, wip, self.graph_order())?;
            let watched = watcher
                .map(|w| {
                    w.join()
                        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
                })
                .transpose()?;
            Ok::<_, Error>((graph, watched))
        })?;
        let (watcher, opening_pause) = match watched {
            Some((w, p)) => {
                dirty.get_or_init(|| w.dirty());
                (Some(w), Some(p))
            }
            None => (None, None),
        };
        *lock(&slot.watcher) = watcher;
        *lock(&slot.folder.live) = Arc::downgrade(&repo);
        let open = OpenRepo {
            config_stamp: config_stamp(&repo),
            config_hash: config::config_meaningful_hash(&repo),
            repo,
            graph: Arc::new(graph),
            graph_version: 0,
            slot: Arc::new(slot),
        };
        let mut opened = opened(id, &open);
        self.keep_commit_graph(&open);
        self.lock().insert(id, open);
        // Only let watcher callbacks fire once `id` is registered in `self.open`.
        drop(opening_pause);
        let state = self.read_state(id, status_pending).inspect_err(|_| {
            let _ = self.close(id);
        })?;
        opened.state = Some(state);
        self.record_timing("open", started);
        Ok(opened)
    }

    /// Whether `root` is an open repository or a linked worktree belonging to one.
    #[must_use]
    pub fn knows_root(&self, root: &Path) -> bool {
        let key = folder_key(root);
        let common = gix::open(root).ok().map(|g| folder_key(g.common_dir()));
        // The disk is asked with the list let go: a slow drive would hold up every command.
        let open: Vec<OpenRepo> = self.lock().values().cloned().collect();
        open.iter().any(|o| {
            o.slot.root_key == key
                || common
                    .as_ref()
                    .is_some_and(|c| folder_key(o.repo.gix().common_dir()) == *c)
        })
    }

    /// The repository at `path`; one already open (a reloaded window opens its
    /// repos again) is shared with its caches, unless its config changed since.
    fn reuse_or_open(&self, path: impl AsRef<Path>) -> Result<Arc<Repo>, Error> {
        let (repo, reused) = self.lookup_open_or_fresh(path, true)?;
        if reused {
            crate::caches::invalidate_worktree_caches(&repo, true);
        }
        Ok(repo)
    }

    fn lookup_open_or_fresh(
        &self,
        path: impl AsRef<Path>,
        match_config: bool,
    ) -> Result<(Arc<Repo>, bool), Error> {
        if !match_config {
            let key = folder_key(path.as_ref());
            let open = self
                .lock()
                .values()
                .find(|o| o.slot.root_key == key)
                .map(|o| o.repo.clone());
            if let Some(repo) = open {
                return Ok((repo, true));
            }
        }
        let fresh = repo::open(path)?;
        let root_key = folder_key(fresh.root());
        let stamp = match_config.then(|| config_stamp(&fresh));
        let same = self
            .lock()
            .values()
            .find(|o| {
                o.slot.root_key == root_key && (!match_config || Some(o.config_stamp) == stamp)
            })
            .map(|o| o.repo.clone());
        Ok(match same {
            Some(repo) => (repo, true),
            None => (Arc::new(fresh), false),
        })
    }

    /// Status, any stopped merge / rebase / cherry-pick, and the Undo / Redo labels of repo
    /// `id`: what the repo view reads after every write or outside change, in one call.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Read`].
    pub fn repo_state(&self, id: u32) -> Result<RepoState, Error> {
        self.read_state(id, false)
    }

    /// As [`Session::repo_state`], leaving the files for later when `status_pending`.
    fn read_state(&self, id: u32, status_pending: bool) -> Result<RepoState, Error> {
        let read = self.next_state_read();
        let status = if status_pending {
            let repo = self.get(id)?.repo;
            Status {
                root: repo.root().to_owned(),
                head: repo.head()?,
                entries: Vec::new(),
            }
        } else {
            self.repo_status(id)?
        };
        self.state_with(id, read, status, status_pending)
    }

    /// The number of a state read about to start.
    fn next_state_read(&self) -> u32 {
        self.state_reads.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// The state of repo `id` around `status`, whose read was numbered `read` before it began.
    fn state_with(
        &self,
        id: u32,
        read: u32,
        status: Status,
        status_pending: bool,
    ) -> Result<RepoState, Error> {
        let open = self.get(id)?;
        let log = OpLog::for_repo(&open.repo);
        let (undo, redo) = log.undo_redo_labels()?;
        let undo_drift = log.undo_drift(&open.repo, (!status_pending).then_some(&status));
        Ok(RepoState {
            read,
            status,
            status_pending,
            merge: self.merge_state(id)?,
            rebase: self.rebase_state(id)?,
            sequencer: self.sequencer_state(id)?,
            undo,
            undo_drift,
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

    /// Rows of repo `id` whose commit changed a path containing `query`; see
    /// [`Graph::find_in_files`]. A newer search of the same repo stops this one.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Read`], or [`Error::Cancelled`] once a newer
    /// search took over.
    pub fn find_in_files(&self, id: u32, query: &str) -> Result<Vec<usize>, Error> {
        let open = self.get(id)?;
        let cancel = crate::task::Cancel::default();
        open.slot.finding.start(&cancel);
        open.graph.find_in_files(&open.repo, query, &cancel)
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
            let Ok(slot) = self.get(id).map(|o| o.slot) else {
                continue;
            };
            // A refresh under way finishes first; one started after reads the new order.
            let _one_refresh = lock(&slot.folder.refreshing);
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
        let (closed, last_for_root) = {
            let mut open = self.lock();
            let closed = open.remove(&id).ok_or(Error::UnknownRepo(id))?;
            let key = &closed.slot.root_key;
            let last = !open.values().any(|o| o.slot.root_key == *key);
            if last {
                self.cancel_all_at(key);
            }
            (closed, last)
        };
        self.hide(id);
        if last_for_root {
            lock(&self.last_auto_maintain).remove(&closed.slot.root_key);
        }
        closed.slot.shut();
        Ok(())
    }

    /// Every job, live first, then ended ones newest first.
    #[must_use]
    pub fn jobs(&self) -> &Jobs {
        &self.jobs
    }

    /// Returns recent local operation timings, newest first (capped at 50).
    #[must_use]
    pub fn recent_timings(&self) -> Vec<TimingSample> {
        lock(&self.timings).iter().rev().cloned().collect()
    }

    fn record_timing(&self, op: &str, started: Instant) {
        let elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let mut timings = lock(&self.timings);
        if timings.len() >= MAX_TIMING_SAMPLES {
            timings.pop_front();
        }
        timings.push_back(TimingSample {
            op: op.to_owned(),
            elapsed_ms,
            at: crate::clock::now_secs(),
        });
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
}

#[cfg(test)]
mod tests {
    use super::tasks::Slot;
    use super::*;
    use crate::task::Cancel;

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

    #[test]
    fn a_tab_opens_on_its_history_and_reads_its_files_on_the_first_refresh() {
        let repo = crate::testing::TestRepo::init();
        repo.write("a.txt", "a\n").commit_all("init");
        repo.git(&["switch", "-q", "-c", "side"]);
        repo.write("a.txt", "side\n").commit_all("side");
        repo.git(&["switch", "-q", "main"]);
        repo.write("a.txt", "main\n").commit_all("main");
        assert!(!repo.git_ok(&["merge", "-q", "side"]));
        let session = Session::default();

        for guess in [false, true] {
            let opening = session.open_tab(repo.path(), guess, |_| {}).unwrap();
            assert_eq!(opening.rows, 3 + usize::from(guess));
            let state = opening.state.unwrap();
            assert!(state.status_pending);
            assert!(state.status.entries.is_empty());
            assert_eq!(state.status.root, opening.root);
            assert_eq!(
                state.status.head,
                crate::repo::Head::Branch {
                    name: "main".into()
                }
            );
            assert!(state.merge.is_some(), "a stopped merge shows at once");

            let read = session.refresh(opening.id).unwrap();
            assert_eq!(read.rows, 4, "with the working-copy row");
            assert_eq!(read.graph_version, u32::from(!guess));
            let state = read.state.unwrap();
            assert!(!state.status_pending);
            assert_eq!(state.status.entries.len(), 1);
            session.close(opening.id).unwrap();
        }
    }

    #[test]
    fn a_repo_is_first_shown_once_for_each_time_it_opens() {
        let repo = crate::testing::TestRepo::init();
        repo.write("a.txt", "a\n").commit_all("init");
        let session = Session::default();
        let id = session.open(repo.path()).unwrap().id;
        assert!(session.show(id, false).unwrap());
        session.hide(id);
        assert!(!session.show(id, false).unwrap());
        session.close(id).unwrap();

        let again = session.open(repo.path()).unwrap().id;
        assert!(session.show(again, false).unwrap());
    }

    #[test]
    fn closing_a_repo_stops_its_work_and_drops_what_it_kept() {
        let repo = crate::testing::TestRepo::init();
        repo.write("a.txt", "a\n").commit_all("init");
        let session = Session::default();
        let id = session.open_watched(repo.path(), |_| {}).unwrap().id;
        let slot = session.get(id).unwrap().slot;
        let running = [(); 4].map(|()| Cancel::default());
        slot.prediction.start(&running[0]);
        slot.lfs_plan.start(&running[1]);
        slot.warming.start(&running[2]);
        slot.follow_plan.start(&running[3]);
        assert!(!running.iter().any(Cancel::is_cancelled));

        session.close(id).unwrap();
        assert!(running.iter().all(Cancel::is_cancelled));
        assert!(!slot.watched());
        let kept = Arc::downgrade(&slot);
        drop(slot);
        // A background read started by the open may hold it a moment longer.
        let until = Instant::now() + std::time::Duration::from_secs(5);
        while kept.upgrade().is_some() {
            assert!(Instant::now() < until, "the closed repo is still held");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(matches!(session.close(id), Err(Error::UnknownRepo(_))));
    }

    #[test]
    fn open_tab_registers_id_before_watcher_reports_changes() {
        let repo = crate::testing::TestRepo::init();
        repo.write("a.txt", "a\n").commit_all("init");
        let session = Arc::new(Session::default());
        let seen_ok = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let missing_id = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (s_cb, ok_cb, miss_cb) = (session.clone(), seen_ok.clone(), missing_id.clone());
        let opened = session
            .open_tab(repo.path(), false, move |id| {
                if s_cb.get(id).is_err() {
                    miss_cb.store(true, Ordering::SeqCst);
                } else {
                    ok_cb.store(true, Ordering::SeqCst);
                }
            })
            .unwrap();
        assert!(session.get(opened.id).is_ok());
        repo.write("b.txt", "b\n");
        let until = Instant::now() + std::time::Duration::from_secs(5);
        while !seen_ok.load(Ordering::SeqCst) && Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(!missing_id.load(Ordering::SeqCst));
        assert!(seen_ok.load(Ordering::SeqCst));
    }
}
