use std::collections::HashSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use notify::event::ModifyKind;
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};

use crate::repo::{Error, Repo, read_err};

/// Quiet time before a burst of changes is reported (spike 4.4).
pub const DEBOUNCE: Duration = Duration::from_millis(100);
/// A change storm is still reported at least this often.
pub const MAX_WAIT: Duration = Duration::from_secs(1);

/// Watches a repository's work tree and refs, and calls back once per burst of
/// changes. Ignored top-level folders (Unity's `Library/`, `Temp/`...) are not
/// watched at all. Stops when dropped.
pub struct RepoWatcher {
    _watcher: Arc<Mutex<RecommendedWatcher>>,
    paused: Arc<AtomicUsize>,
    refs_paused: Arc<AtomicUsize>,
    worktree_epoch: Arc<AtomicU64>,
}

/// While alive, changes are not reported: gitgud's own git operations refresh by
/// themselves.
pub struct Paused(Arc<AtomicUsize>);

impl Drop for Paused {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// While alive, `.git` ref/config changes are not reported while work-tree
/// edits continue to arrive: used by network operations that move refs without
/// touching the working tree.
pub struct PausedRefs(Arc<AtomicUsize>);

impl Drop for PausedRefs {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

enum Msg {
    Changed,
    NewTopLevel(PathBuf),
    GitignoreChanged,
}

impl RepoWatcher {
    /// # Errors
    /// [`Error::Read`] when the OS watch or the ignore rules can't be set up.
    pub fn start(repo: Arc<Repo>, on_change: impl Fn() + Send + 'static) -> Result<Self, Error> {
        let root = repo.root().to_owned();
        let gix = repo.gix();
        let git_dir = gix.git_dir().to_owned();
        let common = gix.common_dir().to_owned();
        let common_dir = (common != git_dir).then_some(common);
        let dirs = top_level_dirs(&root)?;
        let ignored_set = ignored_top_level(&repo, &dirs)?;
        let ignored = Arc::new(Mutex::new(ignored_set));
        let paused = Arc::new(AtomicUsize::new(0));
        let refs_paused = Arc::new(AtomicUsize::new(0));
        let worktree_epoch = Arc::new(AtomicU64::new(0));
        let (tx, rx) = mpsc::channel();

        let filter = Filter {
            root: root.clone(),
            git_dir: git_dir.clone(),
            common_dir: common_dir.clone(),
            ignored: ignored.clone(),
            worktree_epoch: worktree_epoch.clone(),
        };
        let handler_paused = paused.clone();
        let handler_refs_paused = refs_paused.clone();
        let handler = move |event: notify::Result<Event>| {
            let is_paused = handler_paused.load(Ordering::SeqCst) > 0;
            let is_refs_paused = handler_refs_paused.load(Ordering::SeqCst) > 0;
            if let Ok(event) = event {
                filter.route(&event, &tx, is_paused, is_refs_paused);
            }
        };
        let watcher = Arc::new(Mutex::new(
            notify::recommended_watcher(handler).map_err(read_err)?,
        ));

        let mut watched_top = HashSet::new();
        {
            let mut w = watcher
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            w.watch(&root, RecursiveMode::NonRecursive)
                .map_err(read_err)?;
            w.watch(&git_dir, RecursiveMode::NonRecursive)
                .map_err(read_err)?;
            let refs = git_dir.join("refs");
            if refs.is_dir() {
                w.watch(&refs, RecursiveMode::Recursive).map_err(read_err)?;
            }
            if let Some(common) = &common_dir {
                w.watch(common, RecursiveMode::NonRecursive)
                    .map_err(read_err)?;
                let common_refs = common.join("refs");
                if common_refs.is_dir() {
                    w.watch(&common_refs, RecursiveMode::Recursive)
                        .map_err(read_err)?;
                }
            }
            let ignored_now = ignored
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone();
            for dir in dirs {
                if !dir.file_name().is_some_and(|n| ignored_now.contains(n)) {
                    w.watch(&dir, RecursiveMode::Recursive).map_err(read_err)?;
                    watched_top.insert(dir);
                }
            }
        }

        let weak = Arc::downgrade(&watcher);
        std::thread::Builder::new()
            .name("gitgud-watch".into())
            .spawn(move || debounce(&rx, &weak, &root, &ignored, &mut watched_top, &on_change))
            .map_err(read_err)?;

        Ok(Self {
            _watcher: watcher,
            paused,
            refs_paused,
            worktree_epoch,
        })
    }

    pub fn pause(&self) -> Paused {
        self.paused.fetch_add(1, Ordering::SeqCst);
        Paused(self.paused.clone())
    }

    pub fn pause_refs(&self) -> PausedRefs {
        self.refs_paused.fetch_add(1, Ordering::SeqCst);
        PausedRefs(self.refs_paused.clone())
    }

    #[must_use]
    pub fn worktree_epoch(&self) -> Arc<AtomicU64> {
        self.worktree_epoch.clone()
    }
}

struct Filter {
    root: PathBuf,
    git_dir: PathBuf,
    common_dir: Option<PathBuf>,
    ignored: Arc<Mutex<HashSet<OsString>>>,
    worktree_epoch: Arc<AtomicU64>,
}

impl Filter {
    fn route(&self, event: &Event, tx: &Sender<Msg>, paused: bool, refs_paused: bool) {
        if matches!(event.kind, EventKind::Access(_)) {
            return;
        }
        let ignored = self
            .ignored
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        for path in &event.paths {
            if let Ok(rel) = path.strip_prefix(&self.git_dir) {
                if !paused && !refs_paused && is_ref_change(rel) {
                    self.worktree_epoch.fetch_add(1, Ordering::SeqCst);
                    let _ = tx.send(Msg::Changed);
                }
                continue;
            }
            if let Some(common) = &self.common_dir
                && let Ok(rel) = path.strip_prefix(common)
            {
                if !paused && !refs_paused && is_ref_change(rel) {
                    self.worktree_epoch.fetch_add(1, Ordering::SeqCst);
                    let _ = tx.send(Msg::Changed);
                }
                continue;
            }
            let Ok(rel) = path.strip_prefix(&self.root) else {
                continue;
            };
            let mut parts = rel.components();
            let Some(top) = parts.next() else {
                continue;
            };
            if top.as_os_str() == ".git" {
                continue;
            }
            let top_level = parts.next().is_none();
            if top_level && top.as_os_str() == ".gitignore" {
                self.worktree_epoch.fetch_add(1, Ordering::SeqCst);
                let _ = tx.send(Msg::GitignoreChanged);
            }
            if top_level
                && matches!(
                    event.kind,
                    EventKind::Create(_) | EventKind::Modify(ModifyKind::Name(_))
                )
                && path.is_dir()
            {
                let _ = tx.send(Msg::NewTopLevel(path.clone()));
            }
            if !paused && !ignored.contains(top.as_os_str()) {
                self.worktree_epoch.fetch_add(1, Ordering::SeqCst);
                let _ = tx.send(Msg::Changed);
            }
        }
    }
}

/// HEAD, the index and refs move on commits, checkouts, fetches and resets; the
/// rest of `.git` (objects, logs, lock files) churns without changing what we show.
fn is_ref_change(rel: &Path) -> bool {
    if rel.extension().is_some_and(|e| e == "lock") {
        return false;
    }
    let first = rel.components().next().and_then(|c| c.as_os_str().to_str());
    matches!(
        first,
        Some(
            "HEAD"
                | "index"
                | "packed-refs"
                | "MERGE_HEAD"
                | "CHERRY_PICK_HEAD"
                | "REVERT_HEAD"
                | "rebase-merge"
                | "rebase-apply"
                | "sequencer"
                | "FETCH_HEAD"
                | "config"
                | "refs"
        )
    )
}

fn debounce(
    rx: &mpsc::Receiver<Msg>,
    watcher: &Weak<Mutex<RecommendedWatcher>>,
    root: &Path,
    ignored: &Mutex<HashSet<OsString>>,
    watched_top: &mut HashSet<PathBuf>,
    on_change: &dyn Fn(),
) {
    debounce_with(
        rx,
        watcher,
        root,
        ignored,
        watched_top,
        (DEBOUNCE, MAX_WAIT),
        on_change,
    );
}

fn debounce_with(
    rx: &mpsc::Receiver<Msg>,
    watcher: &Weak<Mutex<RecommendedWatcher>>,
    root: &Path,
    ignored: &Mutex<HashSet<OsString>>,
    watched_top: &mut HashSet<PathBuf>,
    (quiet, max_wait): (Duration, Duration),
    on_change: &dyn Fn(),
) {
    let mut handle = |msg: Msg| -> bool {
        match msg {
            Msg::Changed => true,
            Msg::NewTopLevel(dir) => {
                if !watched_top.contains(&dir)
                    && let Some(w) = watcher.upgrade()
                    && matches!(is_ignored_dir_at(root, &dir), Ok(false))
                {
                    let watched = w
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .watch(&dir, RecursiveMode::Recursive);
                    match watched {
                        Ok(()) => {
                            watched_top.insert(dir);
                        }
                        Err(e) if dir.exists() => {
                            eprintln!("gitgud: cannot watch {}: {e}", dir.display());
                        }
                        Err(_) => {}
                    }
                }
                false
            }
            Msg::GitignoreChanged => {
                if let Ok(repo) = crate::repo::open(root)
                    && let Ok(dirs) = top_level_dirs(root)
                    && let Ok(new_ignored) = ignored_top_level(&repo, &dirs)
                {
                    *ignored
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner) = new_ignored.clone();
                    if let Some(w) = watcher.upgrade() {
                        let mut guard = w.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                        let drop_dirs: Vec<PathBuf> = watched_top
                            .iter()
                            .filter(|d| d.file_name().is_some_and(|n| new_ignored.contains(n)))
                            .cloned()
                            .collect();
                        for dir in drop_dirs {
                            let _ = guard.unwatch(&dir);
                            watched_top.remove(&dir);
                        }
                        for dir in dirs {
                            let is_ignored =
                                dir.file_name().is_some_and(|n| new_ignored.contains(n));
                            if !is_ignored
                                && !watched_top.contains(&dir)
                                && guard.watch(&dir, RecursiveMode::Recursive).is_ok()
                            {
                                watched_top.insert(dir);
                            }
                        }
                    }
                }
                false
            }
        }
    };
    while let Ok(first) = rx.recv() {
        let mut changed = handle(first);
        let burst = Instant::now();
        loop {
            match rx.recv_timeout(quiet) {
                Ok(msg) => {
                    changed |= handle(msg);
                    if burst.elapsed() >= max_wait {
                        break;
                    }
                }
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
        if changed {
            on_change();
        }
    }
}

fn is_ignored_dir_at(root: &Path, dir: &Path) -> Result<bool, Error> {
    let repo = crate::repo::open(root)?;
    is_ignored_dir(&repo, dir)
}

fn top_level_dirs(root: &Path) -> Result<Vec<PathBuf>, Error> {
    let mut dirs = Vec::new();
    for entry in std::fs::read_dir(root).map_err(read_err)? {
        let entry = entry.map_err(read_err)?;
        if entry.file_name() != ".git" && entry.file_type().map_err(read_err)?.is_dir() {
            dirs.push(entry.path());
        }
    }
    Ok(dirs)
}

fn ignored_top_level(repo: &Repo, dirs: &[PathBuf]) -> Result<HashSet<OsString>, Error> {
    let mut ignored = HashSet::new();
    let gix = repo.gix();
    let index = repo.cached_index()?;
    let mut excludes = gix
        .excludes(&index, None, Default::default())
        .map_err(read_err)?;
    for dir in dirs {
        let rel = dir.strip_prefix(repo.root()).unwrap_or(dir);
        let excluded = excludes
            .at_path(rel, Some(gix::index::entry::Mode::DIR))
            .map_err(read_err)?
            .is_excluded();
        if excluded && let Some(name) = dir.file_name() {
            ignored.insert(name.to_owned());
        }
    }
    Ok(ignored)
}

fn is_ignored_dir(repo: &Repo, dir: &Path) -> Result<bool, Error> {
    let gix = repo.gix();
    let index = repo.cached_index()?;
    let mut excludes = gix
        .excludes(&index, None, Default::default())
        .map_err(read_err)?;
    let rel = dir.strip_prefix(repo.root()).unwrap_or(dir);
    let platform = excludes
        .at_path(rel, Some(gix::index::entry::Mode::DIR))
        .map_err(read_err)?;
    Ok(platform.is_excluded())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ref_change_includes_sequencer_rebase_and_config_paths() {
        for rel in [
            "HEAD",
            "index",
            "packed-refs",
            "MERGE_HEAD",
            "CHERRY_PICK_HEAD",
            "REVERT_HEAD",
            "rebase-merge/msgnum",
            "rebase-apply/next",
            "sequencer/head",
            "FETCH_HEAD",
            "config",
            "refs/heads/main",
        ] {
            assert!(is_ref_change(Path::new(rel)), "{rel}");
        }
        assert!(!is_ref_change(Path::new("index.lock")));
        assert!(!is_ref_change(Path::new("objects/ab/cdef")));
    }

    #[test]
    fn debounce_coalesces_a_burst_into_one_callback() {
        let (tx, rx) = mpsc::channel();
        let (cb_tx, cb_rx) = mpsc::channel();
        let handle = std::thread::spawn(move || {
            let weak: Weak<Mutex<RecommendedWatcher>> = Weak::new();
            let ignored = Mutex::new(HashSet::new());
            let mut watched = HashSet::new();
            debounce_with(
                &rx,
                &weak,
                Path::new(""),
                &ignored,
                &mut watched,
                (Duration::from_millis(50), Duration::from_secs(1)),
                &move || {
                    let _ = cb_tx.send(());
                },
            );
        });
        for _ in 0..50 {
            tx.send(Msg::Changed).unwrap();
        }
        assert!(cb_rx.recv_timeout(Duration::from_secs(2)).is_ok());
        assert!(cb_rx.recv_timeout(Duration::from_millis(150)).is_err());
        drop(tx);
        handle.join().unwrap();
    }

    #[test]
    fn debounce_fires_during_a_sustained_storm_at_max_wait() {
        let (tx, rx) = mpsc::channel();
        let count = Arc::new(AtomicUsize::new(0));
        let count_cb = count.clone();
        let handle = std::thread::spawn(move || {
            let weak: Weak<Mutex<RecommendedWatcher>> = Weak::new();
            let ignored = Mutex::new(HashSet::new());
            let mut watched = HashSet::new();
            debounce_with(
                &rx,
                &weak,
                Path::new(""),
                &ignored,
                &mut watched,
                (Duration::from_millis(60), Duration::from_millis(120)),
                &move || {
                    count_cb.fetch_add(1, Ordering::SeqCst);
                },
            );
        });
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && count.load(Ordering::SeqCst) < 2 {
            tx.send(Msg::Changed).unwrap();
            std::thread::sleep(Duration::from_millis(10));
        }
        drop(tx);
        handle.join().unwrap();
        assert!(count.load(Ordering::SeqCst) >= 2);
    }

    #[test]
    fn route_with_refs_paused_suppresses_git_ref_changes_but_routes_worktree_edits() {
        let root = PathBuf::from("repo");
        let git_dir = root.join(".git");
        let epoch = Arc::new(AtomicU64::new(0));
        let filter = Filter {
            root: root.clone(),
            git_dir: git_dir.clone(),
            common_dir: None,
            ignored: Arc::new(Mutex::new(HashSet::from([OsString::from("Library")]))),
            worktree_epoch: epoch.clone(),
        };
        let (tx, rx) = mpsc::channel();
        let ref_event = |path: PathBuf| Event {
            kind: EventKind::Modify(ModifyKind::Any),
            paths: vec![path],
            attrs: Default::default(),
        };

        for rel in [
            "FETCH_HEAD",
            "refs/remotes/origin/main",
            "packed-refs",
            "config",
        ] {
            filter.route(&ref_event(git_dir.join(rel)), &tx, false, true);
        }
        assert!(
            rx.try_recv().is_err(),
            "refs_paused should drop .git events"
        );
        assert_eq!(epoch.load(Ordering::SeqCst), 0);

        filter.route(&ref_event(root.join("Library/cache.bin")), &tx, false, true);
        assert!(rx.try_recv().is_err(), "ignored dir must not bump epoch");
        assert_eq!(epoch.load(Ordering::SeqCst), 0);

        filter.route(&ref_event(root.join("src/main.rs")), &tx, true, false);
        assert_eq!(
            epoch.load(Ordering::SeqCst),
            0,
            "paused must not bump epoch"
        );

        filter.route(&ref_event(root.join("src/main.rs")), &tx, false, true);
        assert!(
            matches!(rx.try_recv(), Ok(Msg::Changed)),
            "refs_paused must still route worktree edits"
        );
        assert_eq!(epoch.load(Ordering::SeqCst), 1);
        assert!(rx.try_recv().is_err());

        filter.route(&ref_event(git_dir.join("FETCH_HEAD")), &tx, false, false);
        assert!(matches!(rx.try_recv(), Ok(Msg::Changed)));
        assert_eq!(epoch.load(Ordering::SeqCst), 2);
    }
}
