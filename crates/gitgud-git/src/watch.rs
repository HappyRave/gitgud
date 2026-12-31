use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use notify::event::ModifyKind;
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};

use crate::ignored_dirs::IgnoredDirs;
use crate::paths::{is_git_dir, is_repo_path};
use crate::repo::{Error, Repo, read_err};
use crate::sync::lock;

/// Quiet time before a burst of changes is reported (spike 4.4).
pub const DEBOUNCE: Duration = Duration::from_millis(100);
/// A change storm is still reported at least this often.
pub const MAX_WAIT: Duration = Duration::from_secs(1);
/// Cap on distinct worktree paths tracked before falling back to a full status scan.
pub const MAX_PATCH_PATHS: usize = 64;

/// Changes observed by the watcher since a cached status epoch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WatchDelta {
    Unchanged,
    Paths(Vec<String>),
    FullRescan,
}

/// Bounded set of worktree-relative paths dirty since each epoch.
#[derive(Debug, Default)]
pub struct WatchDirty {
    epoch: u64,
    full_rescan_epoch: u64,
    paths: HashMap<String, u64>,
    /// Whether Unity's `.meta` files may have changed since [`WatchDirty::take_metas_moved`].
    metas_moved: bool,
}

impl WatchDirty {
    #[must_use]
    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    #[must_use]
    pub fn metas_moved(&self) -> bool {
        self.metas_moved
    }

    pub fn take_metas_moved(&mut self) -> bool {
        std::mem::take(&mut self.metas_moved)
    }

    pub fn mark_full(&mut self) -> u64 {
        self.metas_moved = true;
        self.mark_full_but_metas()
    }

    fn mark_full_but_metas(&mut self) -> u64 {
        self.epoch += 1;
        self.full_rescan_epoch = self.epoch;
        self.paths.clear();
        self.epoch
    }

    pub fn mark_path(&mut self, path: String) -> u64 {
        self.epoch += 1;
        if self.paths.len() >= MAX_PATCH_PATHS && !self.paths.contains_key(&path) {
            self.full_rescan_epoch = self.epoch;
            self.paths.clear();
        } else {
            self.paths.insert(path, self.epoch);
        }
        self.epoch
    }

    #[must_use]
    pub fn changes_since(&self, cached_epoch: u64) -> WatchDelta {
        if self.epoch == cached_epoch {
            return WatchDelta::Unchanged;
        }
        if self.full_rescan_epoch > cached_epoch {
            return WatchDelta::FullRescan;
        }
        let paths: Vec<String> = self
            .paths
            .iter()
            .filter(|&(_, &epoch)| epoch > cached_epoch)
            .map(|(path, _)| path.clone())
            .collect();
        if paths.is_empty() || paths.len() > MAX_PATCH_PATHS {
            WatchDelta::FullRescan
        } else {
            WatchDelta::Paths(paths)
        }
    }

    pub fn prune_through(&mut self, epoch: u64) {
        self.full_rescan_epoch = self.full_rescan_epoch.max(epoch.min(self.epoch));
        self.paths.retain(|_, e| *e > epoch);
    }
}

/// Whether `path` can safely be patched incrementally in status via `status_of`
/// (normalized repo-relative path that cannot alter ignore/attribute/submodule rules).
#[must_use]
pub fn is_incremental_path(path: &str) -> bool {
    let p = Path::new(path);
    if !is_repo_path(path) || p.iter().any(is_git_dir) {
        return false;
    }
    let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
        return true;
    };
    let is_meta_rule = if cfg!(windows) {
        name.eq_ignore_ascii_case(".gitignore")
            || name.eq_ignore_ascii_case(".gitattributes")
            || name.eq_ignore_ascii_case(".gitmodules")
    } else {
        matches!(name, ".gitignore" | ".gitattributes" | ".gitmodules")
    };
    !is_meta_rule
}

fn rel_to_git_path(rel: &Path) -> Option<String> {
    let mut parts = Vec::new();
    for component in rel.components() {
        let Component::Normal(seg) = component else {
            return None;
        };
        let s = seg.to_str()?;
        parts.push(s);
    }
    if parts.is_empty() {
        return None;
    }
    Some(parts.join("/"))
}

#[derive(Clone, Copy, Default)]
struct PauseState {
    paused: usize,
    refs_paused: usize,
    /// Refs pauses that hold HEAD, index and local branch moves for later.
    checking_refs: usize,
}

/// Watches a repository's work tree and refs, and calls back once per burst of
/// changes. Ignored top-level folders (Unity's `Library/`, `Temp/`...) are not
/// watched at all, deeper ones are watched but not reported. Stops when dropped.
pub struct RepoWatcher {
    watcher: Option<Arc<Mutex<RecommendedWatcher>>>,
    thread: Option<std::thread::JoinHandle<()>>,
    pause: Arc<Mutex<PauseState>>,
    dirty: Arc<Mutex<WatchDirty>>,
    held: Arc<AtomicBool>,
    tx: Sender<Msg>,
}

impl Drop for RepoWatcher {
    fn drop(&mut self) {
        drop(self.watcher.take());
        let _ = self.tx.send(Msg::Stop);
        if let Some(handle) = self.thread.take()
            && std::thread::current().id() != handle.thread().id()
        {
            let _ = handle.join();
        }
    }
}

/// While alive, changes are not reported. Work-tree edits are still noted as
/// dirty, and reported once the pause ends unless [`RepoWatcher::catch_up`] ran.
pub struct Paused {
    state: Arc<Mutex<PauseState>>,
    tx: Sender<Msg>,
}

impl Drop for Paused {
    fn drop(&mut self) {
        let mut s = lock(&self.state);
        s.paused = s.paused.saturating_sub(1);
        drop(s);
        let _ = self.tx.send(Msg::PauseEnded);
    }
}

/// While alive, `.git` ref/config changes are not reported while work-tree
/// edits continue to arrive: used by network operations that move refs without
/// touching the working tree. HEAD, the index or a local branch moving meanwhile
/// (a commit in a terminal) is held and reported when the pause ends, unless the
/// pause is quiet: then its owner checks for itself.
pub struct PausedRefs {
    state: Arc<Mutex<PauseState>>,
    checking: bool,
    tx: Sender<Msg>,
}

impl Drop for PausedRefs {
    fn drop(&mut self) {
        let mut s = lock(&self.state);
        s.refs_paused = s.refs_paused.saturating_sub(1);
        if self.checking {
            s.checking_refs = s.checking_refs.saturating_sub(1);
        }
        drop(s);
        if self.checking {
            let _ = self.tx.send(Msg::PauseEnded);
        }
    }
}

enum Msg {
    Changed,
    PauseEnded,
    NewTopLevel(PathBuf),
    WatchDir(PathBuf),
    /// The top-level folders git ignores may not be the same: the rules or the index changed.
    IgnoredChanged,
    Stop,
}

fn is_gitignore_name(name: &std::ffi::OsStr) -> bool {
    if cfg!(windows) {
        name.to_string_lossy().eq_ignore_ascii_case(".gitignore")
    } else {
        name == ".gitignore"
    }
}

const STATE_WATCH_DIRS: [&str; 3] = ["rebase-merge", "rebase-apply", "sequencer"];

impl RepoWatcher {
    /// # Errors
    /// [`Error::Read`] when the OS watch or the ignore rules can't be set up.
    pub fn start(repo: Arc<Repo>, on_change: impl Fn() + Send + 'static) -> Result<Self, Error> {
        Self::start_inner(repo, false, on_change).map(|(w, _)| w)
    }

    /// As [`RepoWatcher::start`], beginning paused until the returned guard drops.
    ///
    /// # Errors
    /// [`Error::Read`] when the OS watch or the ignore rules can't be set up.
    pub fn start_paused(
        repo: Arc<Repo>,
        on_change: impl Fn() + Send + 'static,
    ) -> Result<(Self, Paused), Error> {
        let (w, paused) = Self::start_inner(repo, true, on_change)?;
        Ok((w, paused.expect("started paused")))
    }

    fn start_inner(
        repo: Arc<Repo>,
        initially_paused: bool,
        on_change: impl Fn() + Send + 'static,
    ) -> Result<(Self, Option<Paused>), Error> {
        let root = repo.root().to_owned();
        let gix = repo.gix();
        let git_dir = gix.git_dir().to_owned();
        let common = gix.common_dir().to_owned();
        let common_dir = (common != git_dir).then_some(common);
        let dirs = top_level_dirs(&root)?;
        let ignored = ignored_top_level(&repo, &dirs);
        let pause = Arc::new(Mutex::new(PauseState {
            paused: usize::from(initially_paused),
            ..PauseState::default()
        }));
        let dirty = Arc::new(Mutex::new(WatchDirty::default()));
        let held = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();

        let mut filter = Filter {
            root: root.clone(),
            git_dir: git_dir.clone(),
            common_dir: common_dir.clone(),
            ignored: IgnoredDirs::new(gix),
            dirty: dirty.clone(),
            held: held.clone(),
        };
        // Asking the ignore rules can read files: the OS thread only notes what came, or its
        // buffer overflows in a storm. The router stops with the watcher, which holds the sender.
        let (seen_tx, seen_rx) = mpsc::channel();
        let router_tx = tx.clone();
        let router_pause = pause.clone();
        std::thread::Builder::new()
            .name("gitgud-watch-route".into())
            .spawn(move || {
                for (event, p) in seen_rx {
                    filter.take(event, &router_tx, p);
                    let after = *lock(&router_pause);
                    if (p.paused > 0 && after.paused == 0)
                        || (p.checking_refs > 0 && after.checking_refs == 0)
                    {
                        let _ = router_tx.send(Msg::PauseEnded);
                    }
                }
            })
            .map_err(read_err)?;
        let handler_pause = pause.clone();
        let handler = move |event: notify::Result<Event>| {
            let p = *lock(&handler_pause);
            let _ = seen_tx.send((event, p));
        };
        let watcher = Arc::new(Mutex::new(
            notify::recommended_watcher(handler).map_err(read_err)?,
        ));

        let mut watched_top = HashSet::new();
        {
            let mut w = lock(&watcher);
            w.watch(&root, RecursiveMode::NonRecursive)
                .map_err(read_err)?;
            w.watch(&git_dir, RecursiveMode::NonRecursive)
                .map_err(read_err)?;
            let refs = git_dir.join("refs");
            if refs.is_dir() {
                w.watch(&refs, RecursiveMode::Recursive).map_err(read_err)?;
            }
            for sub in STATE_WATCH_DIRS {
                let p = git_dir.join(sub);
                if p.is_dir() {
                    let _ = w.watch(&p, RecursiveMode::Recursive);
                }
            }
            if let Some(common) = &common_dir {
                w.watch(common, RecursiveMode::NonRecursive)
                    .map_err(read_err)?;
                let common_refs = common.join("refs");
                if common_refs.is_dir() {
                    w.watch(&common_refs, RecursiveMode::Recursive)
                        .map_err(read_err)?;
                }
                for sub in STATE_WATCH_DIRS {
                    let p = common.join(sub);
                    if p.is_dir() {
                        let _ = w.watch(&p, RecursiveMode::Recursive);
                    }
                }
            }
            for dir in dirs {
                if !dir.file_name().is_some_and(|n| ignored.contains(n)) {
                    w.watch(&dir, RecursiveMode::Recursive).map_err(read_err)?;
                    watched_top.insert(dir);
                }
            }
        }

        let weak = Arc::downgrade(&watcher);
        let held_changes = held.clone();
        let thread = std::thread::Builder::new()
            .name("gitgud-watch".into())
            .spawn(move || {
                debounce(
                    &rx,
                    &weak,
                    &root,
                    &mut watched_top,
                    &held_changes,
                    &on_change,
                );
            })
            .map_err(read_err)?;

        let guard = initially_paused.then(|| Paused {
            state: pause.clone(),
            tx: tx.clone(),
        });
        Ok((
            Self {
                watcher: Some(watcher),
                thread: Some(thread),
                pause,
                dirty,
                held,
                tx,
            },
            guard,
        ))
    }

    pub fn pause(&self) -> Paused {
        lock(&self.pause).paused += 1;
        Paused {
            state: self.pause.clone(),
            tx: self.tx.clone(),
        }
    }

    /// The caller is about to read the repo afresh: edits held back by a pause
    /// so far need no report.
    pub fn catch_up(&self) {
        self.held.store(false, Ordering::SeqCst);
    }

    /// Reports a change, as if one had been seen.
    pub fn report(&self) {
        let _ = self.tx.send(Msg::Changed);
    }

    pub fn pause_refs(&self) -> PausedRefs {
        let mut s = lock(&self.pause);
        s.refs_paused += 1;
        s.checking_refs += 1;
        drop(s);
        PausedRefs {
            state: self.pause.clone(),
            checking: true,
            tx: self.tx.clone(),
        }
    }

    /// As [`RepoWatcher::pause_refs`], for work that rewrites the index itself and
    /// checks it afterwards.
    pub fn pause_refs_quiet(&self) -> PausedRefs {
        lock(&self.pause).refs_paused += 1;
        PausedRefs {
            state: self.pause.clone(),
            checking: false,
            tx: self.tx.clone(),
        }
    }

    #[must_use]
    pub fn dirty(&self) -> Arc<Mutex<WatchDirty>> {
        self.dirty.clone()
    }
}

struct Filter {
    root: PathBuf,
    git_dir: PathBuf,
    common_dir: Option<PathBuf>,
    ignored: IgnoredDirs,
    dirty: Arc<Mutex<WatchDirty>>,
    held: Arc<AtomicBool>,
}

impl Filter {
    /// A `.git` change: reported at once, or held while paused when it moves what the
    /// working copy is compared against (gitgud's own writes catch up after them).
    fn git_change(&self, rel: &Path, tx: &Sender<Msg>, p: PauseState) {
        if !is_ref_change(rel) {
            return;
        }
        if p.paused == 0 && p.refs_paused == 0 {
            self.mark_full();
            let _ = tx.send(Msg::Changed);
        } else if moves_checkout(rel) && (p.paused > 0 || p.checking_refs > 0) {
            if p.paused == 0 {
                self.mark_full();
            }
            self.held.store(true, Ordering::SeqCst);
        }
    }

    fn report(&self, tx: &Sender<Msg>, paused: bool) {
        if paused {
            self.held.store(true, Ordering::SeqCst);
        } else {
            let _ = tx.send(Msg::Changed);
        }
    }

    fn mark_full(&self) {
        lock(&self.dirty).mark_full();
    }

    fn mark_path(&self, path: String) {
        lock(&self.dirty).mark_path(path);
    }

    fn take(&mut self, event: notify::Result<Event>, tx: &Sender<Msg>, p: PauseState) {
        match event {
            Ok(event) => self.route(&event, tx, p),
            Err(e) => {
                eprintln!("gitgud: watching {} failed: {e}", self.root.display());
                self.mark_full();
                self.report(tx, p.paused > 0);
            }
        }
    }

    fn route(&mut self, event: &Event, tx: &Sender<Msg>, p: PauseState) {
        let paused = p.paused > 0;
        if matches!(event.kind, EventKind::Access(_)) {
            return;
        }
        if event.need_rescan() {
            self.mark_full();
            self.report(tx, paused);
            return;
        }
        for path in &event.paths {
            if let Ok(rel) = path.strip_prefix(&self.git_dir) {
                if rel == Path::new("index") {
                    self.ignored.forget();
                    let _ = tx.send(Msg::IgnoredChanged);
                }
                if matches!(event.kind, EventKind::Create(_))
                    && rel.components().count() == 1
                    && rel
                        .file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| STATE_WATCH_DIRS.contains(&n))
                    && path.is_dir()
                {
                    let _ = tx.send(Msg::WatchDir(path.clone()));
                }
                self.git_change(rel, tx, p);
                continue;
            }
            if let Some(common) = &self.common_dir
                && let Ok(rel) = path.strip_prefix(common)
            {
                if matches!(event.kind, EventKind::Create(_))
                    && rel.components().count() == 1
                    && rel
                        .file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| STATE_WATCH_DIRS.contains(&n))
                    && path.is_dir()
                {
                    let _ = tx.send(Msg::WatchDir(path.clone()));
                }
                self.git_change(rel, tx, p);
                continue;
            }
            let Ok(rel) = path.strip_prefix(&self.root) else {
                continue;
            };
            let mut parts = rel.components();
            let Some(top) = parts.next() else {
                continue;
            };
            if is_git_dir(top.as_os_str()) {
                continue;
            }
            let top_level = parts.next().is_none();
            if rel.file_name().is_some_and(is_gitignore_name) {
                self.ignored.forget();
            }
            if top_level && is_gitignore_name(top.as_os_str()) {
                self.mark_full();
                let _ = tx.send(Msg::IgnoredChanged);
            }
            let new_top_dir = top_level
                && matches!(
                    event.kind,
                    EventKind::Create(_) | EventKind::Modify(ModifyKind::Name(_))
                )
                && path.is_dir();
            if new_top_dir {
                let _ = tx.send(Msg::NewTopLevel(path.clone()));
            }
            let ignored = self.ignored.covers(rel);
            let in_project = rel
                .components()
                .any(|c| c.as_os_str() == "Assets" || c.as_os_str() == "Packages");
            self.note_metas(&event.kind, path, !ignored || in_project);
            if !ignored {
                let is_rename = matches!(event.kind, EventKind::Modify(ModifyKind::Name(_)));
                if !new_top_dir
                    && !is_rename
                    && let Some(git_path) = rel_to_git_path(rel)
                    && is_incremental_path(&git_path)
                {
                    self.mark_path(git_path);
                } else {
                    lock(&self.dirty).mark_full_but_metas();
                }
                self.report(tx, paused);
            }
        }
    }

    /// Notes a `.meta` file that changed, or, where a folder can hold some, one that may have
    /// come or gone.
    fn note_metas(&self, kind: &EventKind, path: &Path, holds_metas: bool) {
        if lock(&self.dirty).metas_moved {
            return;
        }
        let edit = matches!(kind, EventKind::Modify(kind) if !matches!(kind, ModifyKind::Name(_)));
        if path.extension().is_some_and(|e| e == "meta") || holds_metas && !edit && !path.is_file()
        {
            lock(&self.dirty).metas_moved = true;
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

/// HEAD, the index or a local branch: what a fetch or push never moves, but a
/// commit, checkout or `git add` elsewhere does.
fn moves_checkout(rel: &Path) -> bool {
    rel == Path::new("HEAD") || rel == Path::new("index") || rel.starts_with("refs/heads")
}

fn debounce(
    rx: &mpsc::Receiver<Msg>,
    watcher: &Weak<Mutex<RecommendedWatcher>>,
    root: &Path,
    watched_top: &mut HashSet<PathBuf>,
    held: &AtomicBool,
    on_change: &dyn Fn(),
) {
    debounce_with(
        rx,
        watcher,
        root,
        watched_top,
        held,
        (DEBOUNCE, MAX_WAIT),
        on_change,
    );
}

fn debounce_with(
    rx: &mpsc::Receiver<Msg>,
    watcher: &Weak<Mutex<RecommendedWatcher>>,
    root: &Path,
    watched_top: &mut HashSet<PathBuf>,
    held: &AtomicBool,
    (quiet, max_wait): (Duration, Duration),
    on_change: &dyn Fn(),
) {
    let mut handle = |msg: Msg| -> bool {
        match msg {
            Msg::Changed => true,
            Msg::PauseEnded | Msg::Stop => false,
            Msg::WatchDir(dir) => {
                if let Some(w) = watcher.upgrade()
                    && dir.is_dir()
                {
                    let _ = lock(&w).watch(&dir, RecursiveMode::Recursive);
                }
                false
            }
            Msg::NewTopLevel(dir) => {
                if let Some(w) = watcher.upgrade()
                    && crate::repo::open(root).is_ok_and(|repo| !is_ignored_dir(&repo, &dir))
                {
                    let mut guard = lock(&w);
                    // Deleted and made again: the old watch died with the old folder.
                    if watched_top.remove(&dir) {
                        let _ = guard.unwatch(&dir);
                    }
                    match guard.watch(&dir, RecursiveMode::Recursive) {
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
            Msg::IgnoredChanged => {
                if let Ok(repo) = crate::repo::open(root)
                    && let Ok(dirs) = top_level_dirs(root)
                    && let Some(w) = watcher.upgrade()
                {
                    let new_ignored = ignored_top_level(&repo, &dirs);
                    let mut guard = lock(&w);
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
                        let is_ignored = dir.file_name().is_some_and(|n| new_ignored.contains(n));
                        if !is_ignored
                            && !watched_top.contains(&dir)
                            && guard.watch(&dir, RecursiveMode::Recursive).is_ok()
                        {
                            watched_top.insert(dir);
                        }
                    }
                }
                false
            }
        }
    };
    while let Ok(first) = rx.recv() {
        if matches!(first, Msg::Stop) {
            return;
        }
        let mut pause_ended = false;
        let mut ignored_changed = false;
        let mut changed = false;
        let mut take = |msg: Msg| match msg {
            // Reads the index: once a burst is enough.
            Msg::IgnoredChanged => ignored_changed = true,
            msg => {
                pause_ended |= matches!(msg, Msg::PauseEnded);
                changed |= handle(msg);
            }
        };
        take(first);
        let burst = Instant::now();
        loop {
            match rx.recv_timeout(quiet) {
                Ok(Msg::Stop) => return,
                Ok(msg) => {
                    take(msg);
                    if burst.elapsed() >= max_wait {
                        break;
                    }
                }
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
        if ignored_changed {
            handle(Msg::IgnoredChanged);
        }
        if pause_ended {
            changed |= held.swap(false, Ordering::SeqCst);
        }
        if changed {
            on_change();
        }
    }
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

/// The names of those in `dirs` that git ignores and follows no file in.
fn ignored_top_level(repo: &Repo, dirs: &[PathBuf]) -> HashSet<OsString> {
    let mut known = IgnoredDirs::new(repo.gix());
    dirs.iter()
        .filter(|dir| known.covers(dir.strip_prefix(repo.root()).unwrap_or(dir)))
        .filter_map(|dir| dir.file_name().map(ToOwned::to_owned))
        .collect()
}

fn is_ignored_dir(repo: &Repo, dir: &Path) -> bool {
    IgnoredDirs::new(repo.gix()).covers(dir.strip_prefix(repo.root()).unwrap_or(dir))
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use super::*;
    use crate::testing::TestRepo;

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
            let mut watched = HashSet::new();
            debounce_with(
                &rx,
                &weak,
                Path::new(""),
                &mut watched,
                &AtomicBool::new(false),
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
            let mut watched = HashSet::new();
            debounce_with(
                &rx,
                &weak,
                Path::new(""),
                &mut watched,
                &AtomicBool::new(false),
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
        let repo = TestRepo::init();
        repo.write(".gitignore", "Library/\n")
            .write("Library/cache.bin", "x");
        let root = repo.path().to_owned();
        let git_dir = root.join(".git");
        let dirty = Arc::new(Mutex::new(WatchDirty::default()));
        let mut filter = Filter {
            root: root.clone(),
            git_dir: git_dir.clone(),
            common_dir: None,
            ignored: IgnoredDirs::new(crate::repo::open(&root).unwrap().gix()),
            dirty: dirty.clone(),
            held: Arc::default(),
        };
        let (tx, rx) = mpsc::channel();
        let ref_event = |path: PathBuf| Event {
            kind: EventKind::Modify(ModifyKind::Any),
            paths: vec![path],
            attrs: Default::default(),
        };
        let idle = PauseState::default();
        let paused = PauseState {
            paused: 1,
            ..PauseState::default()
        };
        let refs_paused = PauseState {
            refs_paused: 1,
            ..PauseState::default()
        };
        let checking = PauseState {
            refs_paused: 1,
            checking_refs: 1,
            ..PauseState::default()
        };

        for rel in [
            "FETCH_HEAD",
            "refs/remotes/origin/main",
            "packed-refs",
            "config",
        ] {
            filter.route(&ref_event(git_dir.join(rel)), &tx, refs_paused);
        }
        assert!(
            rx.try_recv().is_err(),
            "refs_paused should drop .git events"
        );
        assert_eq!(dirty.lock().unwrap().epoch(), 0);

        filter.route(&ref_event(root.join("Library/cache.bin")), &tx, refs_paused);
        assert!(rx.try_recv().is_err(), "ignored dir must not bump epoch");
        assert_eq!(dirty.lock().unwrap().epoch(), 0);

        filter.route(&ref_event(root.join("src/main.rs")), &tx, paused);
        assert!(rx.try_recv().is_err(), "paused must not report");
        assert!(filter.held.load(Ordering::SeqCst), "but holds the report");
        assert_eq!(dirty.lock().unwrap().epoch(), 1, "and notes the path");

        filter.route(&ref_event(root.join("src/main.rs")), &tx, refs_paused);
        assert!(
            matches!(rx.try_recv(), Ok(Msg::Changed)),
            "refs_paused must still route worktree edits"
        );
        {
            let d = dirty.lock().unwrap();
            assert_eq!(d.epoch(), 2);
            assert_eq!(
                d.changes_since(0),
                WatchDelta::Paths(vec!["src/main.rs".into()])
            );
        }
        assert!(rx.try_recv().is_err());

        filter.route(&ref_event(git_dir.join("FETCH_HEAD")), &tx, idle);
        assert!(matches!(rx.try_recv(), Ok(Msg::Changed)));
        {
            let d = dirty.lock().unwrap();
            assert_eq!(d.epoch(), 3);
            assert_eq!(d.changes_since(0), WatchDelta::FullRescan);
            assert_eq!(d.changes_since(2), WatchDelta::FullRescan);
        }

        // While paused by gitgud's own write, a branch move is held, and the write itself
        // knows what it did to the status.
        filter.held.store(false, Ordering::SeqCst);
        let before_paused = dirty.lock().unwrap().epoch();
        filter.route(&ref_event(git_dir.join("refs/heads/main")), &tx, paused);
        assert!(filter.held.load(Ordering::SeqCst));
        assert_eq!(dirty.lock().unwrap().epoch(), before_paused);

        // HEAD/index/refs/heads moving while checking_refs is active marks full rescan and holds.
        for rel in ["HEAD", "index", "refs/heads/main"] {
            filter.held.store(false, Ordering::SeqCst);
            let before = dirty.lock().unwrap().epoch();
            filter.route(&ref_event(git_dir.join(rel)), &tx, checking);
            assert!(filter.held.load(Ordering::SeqCst), "{rel}");
            assert_eq!(
                dirty.lock().unwrap().changes_since(before),
                WatchDelta::FullRescan,
                "{rel}"
            );
        }
    }

    #[test]
    fn only_what_can_move_a_meta_file_says_so() {
        use notify::event::{CreateKind, RemoveKind, RenameMode};

        let repo = TestRepo::init();
        repo.write(".gitignore", "Assets/Vendor/\n")
            .write("Assets/Room.unity", "x")
            .write("Assets/Art/a.png", "x")
            .write("Assets/Vendor/lib.dll", "x")
            .write("Assets/Vendor/Moved/b.png", "x");
        let root = repo.path().to_owned();
        let dirty = Arc::new(Mutex::new(WatchDirty::default()));
        let mut filter = Filter {
            root: root.clone(),
            git_dir: root.join(".git"),
            common_dir: None,
            ignored: IgnoredDirs::new(crate::repo::open(&root).unwrap().gix()),
            dirty: dirty.clone(),
            held: Arc::default(),
        };
        let (tx, _rx) = mpsc::channel();
        let mut moves = |kind: EventKind, rel: &str| {
            let event = Event {
                kind,
                paths: vec![root.join(rel)],
                attrs: Default::default(),
            };
            filter.route(&event, &tx, PauseState::default());
            lock(&dirty).take_metas_moved()
        };
        let edit = EventKind::Modify(ModifyKind::Any);
        let create = EventKind::Create(CreateKind::Any);
        let remove = EventKind::Remove(RemoveKind::Any);
        let rename = EventKind::Modify(ModifyKind::Name(RenameMode::To));
        for (kind, rel) in [
            (edit, "Assets/Room.unity"),
            (edit, "Assets/Art"),
            (create, "Assets/Room.unity"),
            (rename, "Assets/Room.unity"),
            (create, "Assets/Vendor/lib.dll"),
        ] {
            assert!(!moves(kind, rel), "{kind:?} {rel}");
        }
        for (kind, rel) in [
            (edit, "Assets/Room.unity.meta"),
            (remove, "Assets/Room.unity.meta"),
            (create, "Assets/Art"),
            (rename, "Assets/Art"),
            (remove, "Assets/Old"),
            (create, "Assets/Vendor/lib.dll.meta"),
            (rename, "Assets/Vendor/Moved"),
            (remove, "Assets/Vendor/Old"),
            (edit, ".git/index"),
        ] {
            assert!(moves(kind, rel), "{kind:?} {rel}");
        }
    }

    #[test]
    fn watch_dirty_tracks_paths_prunes_and_falls_back_on_overflow() {
        let mut dirty = WatchDirty::default();
        assert_eq!(dirty.changes_since(0), WatchDelta::Unchanged);

        let e1 = dirty.mark_path("a.txt".into());
        let e2 = dirty.mark_path("sub/b.txt".into());
        let e3 = dirty.mark_path("a.txt".into());
        assert_eq!(e1, 1);
        assert_eq!(e2, 2);
        assert_eq!(e3, 3);
        assert_eq!(dirty.changes_since(3), WatchDelta::Unchanged);

        let WatchDelta::Paths(mut paths) = dirty.changes_since(0) else {
            panic!("expected Paths");
        };
        paths.sort();
        assert_eq!(paths, vec!["a.txt", "sub/b.txt"]);
        assert_eq!(
            dirty.changes_since(1),
            dirty.changes_since(1) // stable across calls
        );
        let WatchDelta::Paths(mut after_e1) = dirty.changes_since(1) else {
            panic!("expected Paths after e1");
        };
        after_e1.sort();
        assert_eq!(after_e1, vec!["a.txt", "sub/b.txt"]);

        dirty.prune_through(2);
        assert_eq!(
            dirty.changes_since(2),
            WatchDelta::Paths(vec!["a.txt".into()])
        );

        // Distinct paths up to MAX_PATCH_PATHS stay bounded, next one overflows to FullRescan.
        let mut fresh = WatchDirty::default();
        for i in 0..MAX_PATCH_PATHS {
            fresh.mark_path(format!("f{i}.txt"));
        }
        assert!(
            matches!(fresh.changes_since(0), WatchDelta::Paths(p) if p.len() == MAX_PATCH_PATHS)
        );
        let overflow_epoch = fresh.mark_path("overflow.txt".into());
        assert_eq!(fresh.changes_since(0), WatchDelta::FullRescan);
        assert_eq!(
            fresh.changes_since(overflow_epoch - 1),
            WatchDelta::FullRescan
        );
    }

    #[test]
    fn route_marks_full_rescan_on_renames_meta_files_and_rescan_flag() {
        let repo = TestRepo::init();
        repo.write(".gitignore", "Library/\n")
            .write("Library/cache.bin", "x");
        let root = repo.path().to_owned();
        let git_dir = root.join(".git");
        let dirty = Arc::new(Mutex::new(WatchDirty::default()));
        let mut filter = Filter {
            root: root.clone(),
            git_dir: git_dir.clone(),
            common_dir: None,
            ignored: IgnoredDirs::new(crate::repo::open(&root).unwrap().gix()),
            dirty: dirty.clone(),
            held: Arc::default(),
        };
        let (tx, rx) = mpsc::channel();
        let idle = PauseState::default();

        let rename_event = Event {
            kind: EventKind::Modify(ModifyKind::Name(notify::event::RenameMode::Both)),
            paths: vec![root.join("a.txt"), root.join("b.txt")],
            attrs: Default::default(),
        };
        filter.route(&rename_event, &tx, idle);
        assert!(matches!(rx.try_recv(), Ok(Msg::Changed)));
        assert_eq!(
            dirty.lock().unwrap().changes_since(0),
            WatchDelta::FullRescan
        );

        let e_before = dirty.lock().unwrap().epoch();
        for special in [
            ".gitignore",
            ".gitattributes",
            ".gitmodules",
            "dir/.gitattributes",
        ] {
            let prev = dirty.lock().unwrap().epoch();
            let ev = Event {
                kind: EventKind::Modify(ModifyKind::Any),
                paths: vec![root.join(special)],
                attrs: Default::default(),
            };
            filter.route(&ev, &tx, idle);
            while rx.try_recv().is_ok() {}
            assert_eq!(
                dirty.lock().unwrap().changes_since(prev),
                WatchDelta::FullRescan,
                "{special}"
            );
        }
        assert!(dirty.lock().unwrap().epoch() > e_before);

        let prev = dirty.lock().unwrap().epoch();
        let rescan_event = Event {
            kind: EventKind::Other,
            paths: vec![root.join("a.txt")],
            attrs: Default::default(),
        }
        .set_flag(notify::event::Flag::Rescan);
        filter.route(&rescan_event, &tx, idle);
        assert!(matches!(rx.try_recv(), Ok(Msg::Changed)));
        assert_eq!(
            dirty.lock().unwrap().changes_since(prev),
            WatchDelta::FullRescan
        );
    }

    #[test]
    fn prune_through_forces_full_rescan_for_older_epochs() {
        let mut dirty = WatchDirty::default();
        dirty.mark_path("a.txt".into());
        dirty.mark_path("b.txt".into());
        dirty.prune_through(1);
        assert_eq!(dirty.changes_since(0), WatchDelta::FullRescan);
        assert_eq!(
            dirty.changes_since(1),
            WatchDelta::Paths(vec!["b.txt".into()])
        );
    }
}
