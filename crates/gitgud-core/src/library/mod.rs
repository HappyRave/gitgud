mod file;
mod history;
mod scan;
mod summary;
mod tree;

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use crate::clock::now_secs;
use crate::paths::path_key;
use crate::remote_url::HostKind;
use crate::repo::{self, Error, Repo, Status};
use crate::sync::{lock, map_bounded};
use file::LibraryFile;
use history::UndoSnapshot;
use scan::common_parent;
pub use scan::scan_folder;
pub use summary::inspect_repo_summary;
use summary::summary_of;
use tree::{
    drop_repo_at, folder_label, insert_repos, is_descendant, normalize_orders, push_folder,
    reorder_siblings,
};

/// Maximum depth visited by [`scan_folder`].
pub const DEFAULT_SCAN_DEPTH: usize = 5;

const REFRESH_THREADS: usize = 8;

/// Folder in the Library sidebar tree (R3-A, nested freely, one folder per repo).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryFolder {
    pub id: String,
    pub name: String,
    pub parent_id: Option<String>,
    pub order: usize,
}

/// Cached local-only repository summary shown in the Library table (R3 Q4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RepoSummary {
    pub path: String,
    pub missing: bool,
    pub branch: Option<String>,
    pub detached: bool,
    pub dirty_count: usize,
    #[serde(default)]
    pub untracked_count: usize,
    pub ahead: u32,
    pub behind: u32,
    pub fetched_at: Option<i64>,
    pub locks_held: usize,
    pub locks_checked_at: Option<i64>,
    pub last_activity: Option<i64>,
    pub host: HostKind,
    pub is_unity: bool,
    pub checked_at: i64,
}

/// A repository registered in gitgud's Library.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryRepo {
    pub id: String,
    pub name: String,
    pub path: String,
    pub folder_id: Option<String>,
    pub pinned: bool,
    pub order: usize,
    pub last_opened: Option<i64>,
    pub cached: Option<RepoSummary>,
}

/// Tabs open across the previous session (restored at start-up, R3 Q5).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct OpenTabState {
    pub open_paths: Vec<String>,
    pub active_path: Option<String>,
}

/// Persistent Library configuration stored as JSON.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryState {
    pub version: u32,
    pub folders: Vec<LibraryFolder>,
    pub repos: Vec<LibraryRepo>,
    pub tabs: OpenTabState,
}

impl Default for LibraryState {
    fn default() -> Self {
        Self {
            version: 1,
            folders: Vec::new(),
            repos: Vec::new(),
            tabs: OpenTabState::default(),
        }
    }
}

/// Library state returned to the frontend together with undo/redo labels.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LibrarySnapshot {
    #[serde(flatten)]
    pub state: LibraryState,
    pub undo_action: Option<String>,
    pub redo_action: Option<String>,
}

/// Input entry for [`LibraryStore::add_repos`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AddRepoEntry {
    pub path: String,
    pub folder_path: Option<String>,
    pub name: Option<String>,
}

/// Repository discovered during [`scan_folder`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ScannedRepo {
    pub name: String,
    pub path: String,
    pub already_in_library: bool,
}

/// Directory group returned by [`scan_folder`] (R3 state 3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ScanGroup {
    pub dir: String,
    pub suggested_folder: String,
    pub repos: Vec<ScannedRepo>,
}

/// Full result of [`scan_folder`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ScanResult {
    pub root: String,
    pub total_found: usize,
    pub elapsed_ms: u64,
    pub groups: Vec<ScanGroup>,
    /// On a rescan ([`LibraryStore::rescan_folder`]): the folder's repositories gone from disk.
    #[serde(default)]
    pub gone: Vec<GoneRepo>,
}

/// A Library repository a rescan found missing on disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct GoneRepo {
    pub id: String,
    pub name: String,
    pub path: String,
}

#[derive(Clone)]
struct StoreInner {
    state: LibraryState,
    undo_stack: Vec<Arc<UndoSnapshot>>,
    redo_stack: Vec<Arc<UndoSnapshot>>,
    next_id: u64,
    /// The tabs changed since the last save; see [`LibraryStore::flush`].
    tabs_unsaved: bool,
}

/// Thread-safe, disk-backed Library store with in-memory Library undo/redo.
pub struct LibraryStore {
    file: LibraryFile,
    /// Why `file` couldn't be read: every call answers it, and nothing is ever written over the file.
    broken: Option<String>,
    inner: Mutex<StoreInner>,
    write_lock: Mutex<()>,
}

impl LibraryStore {
    /// Loads the Library from `file`, or initializes an empty store if missing.
    ///
    /// # Errors
    /// [`Error::Read`] when `file` exists but cannot be read or parsed.
    pub fn load(file: PathBuf) -> Result<Self, Error> {
        let file = LibraryFile::new(file);
        let _guard = file.lock()?;
        let state = file.load()?;
        Ok(Self::with_state(file, state, None))
    }

    /// [`LibraryStore::load`], except that a file it can't read gives a store whose every call
    /// answers why, so the app still starts and says so.
    #[must_use]
    pub fn open(file: PathBuf) -> Self {
        let file = LibraryFile::new(file);
        // Another gitgud that never lets go is no reason to show no Library at all.
        let guard = file.lock().inspect_err(|e| eprintln!("gitgud: {e}"));
        let loaded = file.load();
        drop(guard);
        match loaded {
            Ok(state) => Self::with_state(file, state, None),
            Err(e) => {
                eprintln!("gitgud: {e}");
                Self::with_state(file, LibraryState::default(), Some(e.to_string()))
            }
        }
    }

    fn with_state(file: LibraryFile, state: LibraryState, broken: Option<String>) -> Self {
        let next_id = next_numeric_id(&state);
        Self {
            file,
            broken,
            inner: Mutex::new(StoreInner {
                state,
                undo_stack: Vec::new(),
                redo_stack: Vec::new(),
                next_id,
                tabs_unsaved: false,
            }),
            write_lock: Mutex::new(()),
        }
    }

    /// The file the Library is kept in.
    #[must_use]
    pub fn file(&self) -> &Path {
        self.file.path()
    }

    /// Current Library snapshot with undo/redo labels.
    ///
    /// # Errors
    /// [`Error::Read`] when the Library couldn't be read.
    pub fn snapshot(&self) -> Result<LibrarySnapshot, Error> {
        let guard = self.lock()?;
        Ok(make_snapshot(&guard))
    }

    /// Registered repository paths currently in the Library.
    ///
    /// # Errors
    /// [`Error::Read`] when the Library couldn't be read.
    pub fn existing_paths(&self) -> Result<Vec<String>, Error> {
        let guard = self.lock()?;
        Ok(guard.state.repos.iter().map(|r| r.path.clone()).collect())
    }

    /// Whether `root` matches a repository registered in the Library.
    #[must_use]
    pub fn knows_root(&self, root: &Path) -> bool {
        let key = crate::paths::folder_key(root);
        self.existing_paths().is_ok_and(|paths| {
            paths
                .iter()
                .any(|p| crate::paths::folder_key(Path::new(p)) == key)
        })
    }

    /// Whether the repository at `path` had changes when it was last summarized.
    ///
    /// # Errors
    /// [`Error::Read`] when the Library couldn't be read.
    pub fn was_dirty(&self, path: &str) -> Result<bool, Error> {
        let key = path_key(&display_path(Path::new(path)));
        let guard = self.lock()?;
        let repo = guard.state.repos.iter().find(|r| path_key(&r.path) == key);
        Ok(repo
            .and_then(|r| r.cached.as_ref())
            .is_some_and(|c| c.dirty_count > 0))
    }

    /// Adds repositories, creating nested folders for `folder_path` (`"Studio / VR"`)
    /// when needed and skipping repositories already present.
    ///
    /// # Errors
    /// [`Error::Read`] when writing fails.
    pub fn add_repos(&self, entries: &[AddRepoEntry]) -> Result<LibrarySnapshot, Error> {
        if entries.is_empty() {
            return self.snapshot();
        }
        self.edit(|guard| {
            Ok(match insert_repos(guard, entries) {
                0 => None,
                1 => Some("Add repository".to_owned()),
                added => Some(format!("Add {added} repositories")),
            })
        })
    }

    /// Removes a repository from the Library without touching files on disk.
    ///
    /// # Errors
    /// [`Error::Refused`] when `id` is unknown, [`Error::Read`] when writing fails.
    pub fn remove_repo(&self, id: &str) -> Result<LibrarySnapshot, Error> {
        self.edit(|guard| {
            let pos = guard.repo_at(id)?;
            let label = format!("Remove {}", guard.state.repos[pos].name);
            drop_repo_at(guard, pos);
            Ok(Some(label))
        })
    }

    /// Scans the disk folder that holds the repositories of `folder_id` and its subfolders (the
    /// nearest folder all of them sit in) for repositories to add, and lists the folder's
    /// repositories that are gone from disk. New repositories are suggested into `folder_id`.
    ///
    /// # Errors
    /// [`Error::Refused`] when the folder is unknown, holds no repositories, or they share no
    /// folder on disk.
    pub fn rescan_folder(&self, folder_id: &str, max_depth: usize) -> Result<ScanResult, Error> {
        let (label, repos, existing) = {
            let guard = self.lock()?;
            let folders = &guard.state.folders;
            if !folders.iter().any(|f| f.id == folder_id) {
                return Err(Error::Refused("folder is not in the library".into()));
            }
            let repos: Vec<GoneRepo> = guard
                .state
                .repos
                .iter()
                .filter(|r| {
                    r.folder_id
                        .as_deref()
                        .is_some_and(|f| is_descendant(folders, folder_id, f))
                })
                .map(|r| GoneRepo {
                    id: r.id.clone(),
                    name: r.name.clone(),
                    path: r.path.clone(),
                })
                .collect();
            let existing: Vec<String> = guard.state.repos.iter().map(|r| r.path.clone()).collect();
            (folder_label(folders, folder_id), repos, existing)
        };
        if repos.is_empty() {
            return Err(Error::Refused(format!(
                "{label} has no repositories, so there's no folder on disk to rescan"
            )));
        }
        let root = common_parent(repos.iter().map(|r| Path::new(&r.path))).ok_or_else(|| {
            Error::Refused(format!("{label}'s repositories share no folder on disk"))
        })?;
        let gone: Vec<GoneRepo> = repos
            .into_iter()
            .filter(|r| {
                let p = Path::new(&r.path);
                !(p.is_dir() && p.join(".git").exists() && gix::open(p).is_ok())
            })
            .collect();
        let mut result = if root.is_dir() {
            scan_folder(&root, &existing, max_depth)?
        } else {
            ScanResult {
                root: display_path(&root),
                total_found: 0,
                elapsed_ms: 0,
                groups: Vec::new(),
                gone: Vec::new(),
            }
        };
        let scanned_root = PathBuf::from(&result.root);
        for group in &mut result.groups {
            group.suggested_folder = std::iter::once(label.clone())
                .chain(
                    Path::new(&group.dir)
                        .strip_prefix(&scanned_root)
                        .into_iter()
                        .flat_map(|rel| rel.iter().map(|c| c.to_string_lossy().into_owned())),
                )
                .collect::<Vec<_>>()
                .join(" / ");
        }
        result.gone = gone;
        Ok(result)
    }

    /// Applies a scan's choices in one undo step: adds `entries` and removes the repositories
    /// `remove_ids` from the Library (files on disk are left alone).
    ///
    /// # Errors
    /// [`Error::Read`] when writing fails.
    pub fn apply_scan(
        &self,
        entries: &[AddRepoEntry],
        remove_ids: &[String],
    ) -> Result<LibrarySnapshot, Error> {
        self.edit(|guard| {
            let mut removed = 0usize;
            for id in remove_ids {
                if let Some(pos) = guard.state.repos.iter().position(|r| &r.id == id) {
                    drop_repo_at(guard, pos);
                    removed += 1;
                }
            }
            let added = insert_repos(guard, entries);
            Ok(match (added, removed) {
                (0, 0) => None,
                (1, 0) => Some("Add repository".to_owned()),
                (a, 0) => Some(format!("Add {a} repositories")),
                (0, 1) => Some("Remove 1 repository".to_owned()),
                (0, r) => Some(format!("Remove {r} repositories")),
                (a, r) => Some(format!("Rescan: add {a}, remove {r}")),
            })
        })
    }

    /// Updates a repository's path after it moved on disk.
    ///
    /// # Errors
    /// [`Error::Refused`] when `id` is unknown or `new_path` is not a valid git repository.
    pub fn locate_repo(&self, id: &str, new_path: &str) -> Result<LibrarySnapshot, Error> {
        let opened = repo::open(new_path)?;
        let canonical = display_path(opened.root());
        let key = path_key(&canonical);
        let summary = inspect_repo_summary(Path::new(&canonical), None);
        self.edit(|guard| {
            if guard
                .state
                .repos
                .iter()
                .any(|r| r.id != id && path_key(&r.path) == key)
            {
                return Err(Error::Refused(
                    "that repository is already in the library".into(),
                ));
            }
            let pos = guard.repo_at(id)?;
            let LibraryState { repos, tabs, .. } = &mut guard.state;
            let repo = &mut repos[pos];
            let old_path = std::mem::replace(&mut repo.path, canonical.clone());
            let old_key = path_key(&old_path);
            if repo.name == repo_display_name(&old_path) {
                repo.name = repo_display_name(&canonical);
            }
            repo.cached = Some(summary);
            for p in tabs.open_paths.iter_mut().chain(&mut tabs.active_path) {
                if path_key(p) == old_key {
                    p.clone_from(&canonical);
                }
            }
            Ok(Some(format!("Locate {}", repo.name)))
        })
    }

    /// Moves a repository to `folder_id` (or root when `None`) at `order`.
    ///
    /// # Errors
    /// [`Error::Refused`] if the target folder or repository doesn't exist.
    pub fn move_repo(
        &self,
        id: &str,
        folder_id: Option<String>,
        order: usize,
    ) -> Result<LibrarySnapshot, Error> {
        self.edit(|guard| {
            if let Some(fid) = &folder_id
                && !guard.has_folder(fid)
            {
                return Err(Error::Refused("target folder does not exist".into()));
            }
            let pos = guard.repo_at(id)?;
            let repos = &mut guard.state.repos;
            let moved = repos[pos].folder_id != folder_id;
            repos[pos].folder_id = folder_id;
            let reordered = reorder_siblings(repos, pos, order);
            Ok((moved || reordered).then(|| format!("Move {}", repos[pos].name)))
        })
    }

    /// Pins or unpins a repository in the Library.
    ///
    /// # Errors
    /// [`Error::Refused`] if `id` is unknown.
    pub fn pin_repo(&self, id: &str, pinned: bool) -> Result<LibrarySnapshot, Error> {
        self.edit(|guard| {
            let pos = guard.repo_at(id)?;
            let repo = &mut guard.state.repos[pos];
            if repo.pinned == pinned {
                return Ok(None);
            }
            repo.pinned = pinned;
            let verb = if pinned { "Pin" } else { "Unpin" };
            Ok(Some(format!("{verb} {}", repo.name)))
        })
    }

    /// Updates `last_opened` when a repository is opened in a tab.
    ///
    /// # Errors
    /// [`Error::Read`] when writing fails.
    pub fn touch_repo(&self, path: &str) -> Result<(), Error> {
        let key = path_key(&display_path(Path::new(path)));
        self.mutate(|guard| {
            let repo = guard.repo_by_key(&key);
            let known = repo.is_some();
            if let Some(repo) = repo {
                repo.last_opened = Some(now_secs());
            }
            Ok((known, ()))
        })
    }

    /// Creates a new folder under `parent_id` (or root when `None`).
    ///
    /// # Errors
    /// [`Error::Refused`] when `name` is empty or holds a `/`, or `parent_id` is missing.
    pub fn create_folder(
        &self,
        name: &str,
        parent_id: Option<String>,
    ) -> Result<LibrarySnapshot, Error> {
        let trimmed = tree::folder_name(name)?;
        self.edit(|guard| {
            if let Some(pid) = &parent_id
                && !guard.has_folder(pid)
            {
                return Err(Error::Refused("parent folder does not exist".into()));
            }
            push_folder(guard, trimmed, parent_id);
            Ok(Some(format!("Create folder {trimmed}")))
        })
    }

    /// Renames an existing folder.
    ///
    /// # Errors
    /// [`Error::Refused`] when `new_name` is empty or holds a `/`, or `id` doesn't exist.
    pub fn rename_folder(&self, id: &str, new_name: &str) -> Result<LibrarySnapshot, Error> {
        let trimmed = tree::folder_name(new_name)?;
        self.edit(|guard| {
            let pos = guard.folder_at(id)?;
            let name = &mut guard.state.folders[pos].name;
            if name == trimmed {
                return Ok(None);
            }
            let old = std::mem::replace(name, trimmed.to_owned());
            Ok(Some(format!("Rename {old} to {trimmed}")))
        })
    }

    /// Deletes a folder and re-parents its child folders and repos to its parent.
    ///
    /// # Errors
    /// [`Error::Refused`] if `id` doesn't exist.
    pub fn delete_folder(&self, id: &str) -> Result<LibrarySnapshot, Error> {
        self.edit(|guard| {
            let pos = guard.folder_at(id)?;
            let removed = guard.state.folders.remove(pos);
            for f in &mut guard.state.folders {
                if f.parent_id.as_deref() == Some(id) {
                    f.parent_id.clone_from(&removed.parent_id);
                }
            }
            for r in &mut guard.state.repos {
                if r.folder_id.as_deref() == Some(id) {
                    r.folder_id.clone_from(&removed.parent_id);
                }
            }
            normalize_orders(&mut guard.state.folders, removed.parent_id.as_deref());
            normalize_orders(&mut guard.state.repos, removed.parent_id.as_deref());
            Ok(Some(format!("Delete folder {}", removed.name)))
        })
    }

    /// Moves a folder under `parent_id` at `order`, rejecting cycles.
    ///
    /// # Errors
    /// [`Error::Refused`] when `id` or `parent_id` doesn't exist, or moving would form a cycle.
    pub fn move_folder(
        &self,
        id: &str,
        parent_id: Option<String>,
        order: usize,
    ) -> Result<LibrarySnapshot, Error> {
        self.edit(|guard| {
            if parent_id.as_deref() == Some(id) {
                return Err(Error::Refused("cannot move a folder inside itself".into()));
            }
            if let Some(pid) = &parent_id {
                if !guard.has_folder(pid) {
                    return Err(Error::Refused("target folder does not exist".into()));
                }
                if is_descendant(&guard.state.folders, id, pid) {
                    return Err(Error::Refused(
                        "cannot move a folder inside its own subfolder".into(),
                    ));
                }
            }
            let pos = guard.folder_at(id)?;
            let folders = &mut guard.state.folders;
            let moved = folders[pos].parent_id != parent_id;
            folders[pos].parent_id = parent_id;
            let reordered = reorder_siblings(folders, pos, order);
            Ok((moved || reordered).then(|| format!("Move folder {}", folders[pos].name)))
        })
    }

    /// Keeps the open tab list and active tab for restoring on next launch. They reach the disk
    /// with the next save, or [`LibraryStore::flush`].
    ///
    /// # Errors
    /// [`Error::Read`] when the Library couldn't be read.
    pub fn save_tabs(&self, tabs: OpenTabState) -> Result<(), Error> {
        let _writer = lock(&self.write_lock);
        let mut guard = self.lock()?;
        if guard.state.tabs != tabs {
            guard.state.tabs = tabs;
            guard.tabs_unsaved = true;
        }
        Ok(())
    }

    /// Writes tabs that changed since the last save.
    ///
    /// # Errors
    /// [`Error::Read`] when writing fails.
    pub fn flush(&self) -> Result<(), Error> {
        let _writer = lock(&self.write_lock);
        if !self.lock()?.tabs_unsaved {
            return Ok(());
        }
        let _one_gitgud = self.file.lock()?;
        self.catch_up()?;
        let state = self.lock()?.state.clone();
        self.file.save(&state)?;
        self.lock()?.tabs_unsaved = false;
        Ok(())
    }

    /// Undoes the last Library mutation (folder or repo change).
    ///
    /// # Errors
    /// [`Error::Refused`] when there is nothing to undo.
    pub fn undo(&self) -> Result<LibrarySnapshot, Error> {
        self.mutate(|guard| {
            if !guard.undo() {
                return Err(Error::Refused("nothing to undo in Library".into()));
            }
            Ok((true, make_snapshot(guard)))
        })
    }

    /// Redoes the last undone Library mutation.
    ///
    /// # Errors
    /// [`Error::Refused`] when there is nothing to redo.
    pub fn redo(&self) -> Result<LibrarySnapshot, Error> {
        self.mutate(|guard| {
            if !guard.redo() {
                return Err(Error::Refused("nothing to redo in Library".into()));
            }
            Ok((true, make_snapshot(guard)))
        })
    }

    /// Refreshes local-only summaries for `paths` (or all repos if empty) across a bounded worker
    /// pool, updating cached summaries on disk without touching any remote.
    ///
    /// # Errors
    /// [`Error::Read`] if writing the updated cache fails.
    pub fn refresh_summaries(&self, paths: &[String]) -> Result<Vec<RepoSummary>, Error> {
        self.refresh_summaries_with(paths, |_| None)
    }

    /// As [`LibraryStore::refresh_summaries`], taking the repo and status `open_at` already has
    /// for a path instead of scanning it.
    ///
    /// # Errors
    /// As [`LibraryStore::refresh_summaries`].
    pub(crate) fn refresh_summaries_with(
        &self,
        paths: &[String],
        open_at: impl Fn(&Path) -> Option<(Arc<Repo>, Status)> + Sync,
    ) -> Result<Vec<RepoSummary>, Error> {
        type RefreshTarget = (String, Option<(usize, Option<i64>)>);
        let targets: Vec<RefreshTarget> = {
            let guard = self.lock()?;
            let mut seen = HashSet::new();
            let filter_keys: HashSet<String> = paths.iter().map(|p| path_key(p)).collect();
            let mut list = Vec::new();
            for r in &guard.state.repos {
                let k = path_key(&r.path);
                if (!filter_keys.is_empty() && !filter_keys.contains(&k)) || !seen.insert(k) {
                    continue;
                }
                let prev = r
                    .cached
                    .as_ref()
                    .map(|c| (c.locks_held, c.locks_checked_at));
                list.push((r.path.clone(), prev));
            }
            // Allow ad-hoc paths not yet persisted if explicitly asked.
            for p in paths {
                let k = path_key(p);
                if seen.insert(k) {
                    list.push((p.clone(), None));
                }
            }
            list
        };

        if targets.is_empty() {
            return Ok(Vec::new());
        }

        let summaries = map_bounded(&targets, REFRESH_THREADS, |(path, prev)| {
            let path = Path::new(path);
            match open_at(path) {
                Some((repo, status)) => summary_of(path, &repo, Some(&status), *prev),
                None => inspect_repo_summary(path, *prev),
            }
        });

        let by_key: BTreeMap<String, &RepoSummary> =
            summaries.iter().map(|s| (path_key(&s.path), s)).collect();
        self.mutate(|guard| {
            let mut updated = false;
            for repo in &mut guard.state.repos {
                if let Some(summary) = by_key.get(&path_key(&repo.path)) {
                    let mut merged = (*summary).clone();
                    if let Some(existing) = &repo.cached {
                        let keep_existing_locks =
                            match (existing.locks_checked_at, merged.locks_checked_at) {
                                (Some(ea), Some(ma)) => ea >= ma,
                                (Some(_), None) => true,
                                _ => false,
                            };
                        if keep_existing_locks {
                            merged.locks_held = existing.locks_held;
                            merged.locks_checked_at = existing.locks_checked_at;
                        }
                    }
                    repo.cached = Some(merged);
                    updated = true;
                }
            }
            Ok((updated, ()))
        })?;
        Ok(summaries)
    }

    /// Updates cached LFS lock counts for `repo_path` in the Library cache.
    ///
    /// # Errors
    /// [`Error::Read`] when writing fails.
    pub fn update_cached_locks(
        &self,
        repo_path: &str,
        locks_held: usize,
        checked_at: Option<i64>,
    ) -> Result<(), Error> {
        let key = path_key(&display_path(Path::new(repo_path)));
        let mut fallback_summary: Option<RepoSummary> = None;
        loop {
            let need_fallback = {
                let guard = self.lock()?;
                let Some(repo) = guard.state.repos.iter().find(|r| path_key(&r.path) == key) else {
                    return Ok(());
                };
                if repo.cached.is_none() && fallback_summary.is_none() {
                    Some(repo.path.clone())
                } else {
                    None
                }
            };
            if let Some(path) = need_fallback {
                fallback_summary = Some(inspect_repo_summary(Path::new(&path), None));
            }
            let applied = self.mutate(|guard| {
                let Some(repo) = guard.repo_by_key(&key) else {
                    return Ok((false, true));
                };
                let existing = repo.cached.take().or_else(|| fallback_summary.take());
                let Some(mut summary) = existing else {
                    return Ok((false, false));
                };
                summary.locks_held = locks_held;
                summary.locks_checked_at = checked_at;
                repo.cached = Some(summary);
                Ok((true, true))
            })?;
            if applied {
                return Ok(());
            }
        }
    }

    /// Counts locks held by this user in `locks` and persists the check timestamp.
    ///
    /// # Errors
    /// [`Error::Read`] when writing fails.
    pub fn record_locks(&self, root: &Path, locks: &[crate::lfs::LfsLock]) -> Result<(), Error> {
        let ours_count = locks.iter().filter(|l| l.ours).count();
        self.update_cached_locks(
            root.to_string_lossy().as_ref(),
            ours_count,
            Some(now_secs()),
        )
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, StoreInner>, Error> {
        if let Some(why) = &self.broken {
            return Err(Error::Read(why.clone()));
        }
        Ok(lock(&self.inner))
    }

    /// Takes in what another gitgud saved, except its open tabs.
    fn catch_up(&self) -> Result<(), Error> {
        let Some(state) = self.file.load_changed()? else {
            return Ok(());
        };
        let mut guard = self.lock()?;
        guard.next_id = guard.next_id.max(next_numeric_id(&state));
        let tabs = std::mem::take(&mut guard.state.tabs);
        guard.state = LibraryState { tabs, ..state };
        // Each step holds the whole list as it was, without the other gitgud's changes.
        guard.undo_stack.clear();
        guard.redo_stack.clear();
        Ok(())
    }

    /// Runs `f` on a draft of the Library, which replaces the Library once it is on disk.
    /// `f` returns whether it changed anything; if not, the draft is dropped.
    fn mutate<T>(
        &self,
        f: impl FnOnce(&mut StoreInner) -> Result<(bool, T), Error>,
    ) -> Result<T, Error> {
        let _writer = lock(&self.write_lock);
        // Refuses a Library that couldn't be read, before looking at its file again.
        drop(self.lock()?);
        let _one_gitgud = self.file.lock()?;
        self.catch_up()?;
        let mut draft = self.lock()?.clone();
        let (changed, val) = f(&mut draft)?;
        if changed {
            self.file.save(&draft.state)?;
            draft.tabs_unsaved = false;
            *self.lock()? = draft;
        }
        Ok(val)
    }

    /// Makes an undoable change: `f` returns what to call it, or `None` when it changed nothing.
    fn edit(
        &self,
        f: impl FnOnce(&mut StoreInner) -> Result<Option<String>, Error>,
    ) -> Result<LibrarySnapshot, Error> {
        self.mutate(|guard| {
            let before = UndoSnapshot::of(&guard.state);
            let action = f(guard)?;
            let changed = action.is_some();
            if let Some(action) = action {
                guard.record(action, before);
            }
            Ok((changed, make_snapshot(guard)))
        })
    }
}

impl StoreInner {
    fn repo_at(&self, id: &str) -> Result<usize, Error> {
        let found = self.state.repos.iter().position(|r| r.id == id);
        found.ok_or_else(|| Error::Refused("repository is not in the library".into()))
    }

    fn repo_by_key(&mut self, key: &str) -> Option<&mut LibraryRepo> {
        let repos = &mut self.state.repos;
        repos.iter_mut().find(|r| path_key(&r.path) == key)
    }

    fn folder_at(&self, id: &str) -> Result<usize, Error> {
        let found = self.state.folders.iter().position(|f| f.id == id);
        found.ok_or_else(|| Error::Refused("folder does not exist".into()))
    }

    fn has_folder(&self, id: &str) -> bool {
        self.folder_at(id).is_ok()
    }
}

/// Checks whether `root` is a Unity project (`ProjectSettings/ProjectVersion.txt` at the root
/// or one level down).
#[must_use]
pub fn is_unity_project(root: &Path) -> bool {
    crate::unity_scan::find_unity_root(root).is_some()
}

fn make_snapshot(guard: &StoreInner) -> LibrarySnapshot {
    LibrarySnapshot {
        state: guard.state.clone(),
        undo_action: guard.undo_stack.last().map(|u| u.action.clone()),
        redo_action: guard.redo_stack.last().map(|r| r.action.clone()),
    }
}

fn next_numeric_id(state: &LibraryState) -> u64 {
    let max_f = state
        .folders
        .iter()
        .filter_map(|f| f.id.strip_prefix("f-")?.parse::<u64>().ok())
        .max()
        .unwrap_or(0);
    let max_r = state
        .repos
        .iter()
        .filter_map(|r| r.id.strip_prefix("r-")?.parse::<u64>().ok())
        .max()
        .unwrap_or(0);
    max_f.max(max_r) + 1
}

/// Normalizes a filesystem path for display, removing Windows UNC `\\?\` prefixes and trailing
/// slashes.
#[must_use]
pub fn display_path(path: &Path) -> String {
    let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let raw = resolved.to_string_lossy();
    let stripped = if let Some(rest) = raw.strip_prefix(r"\\?\") {
        let bytes = rest.as_bytes();
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            rest
        } else {
            raw.as_ref()
        }
    } else {
        raw.as_ref()
    };
    let trimmed = stripped.trim_end_matches(['/', '\\']);
    if trimmed.is_empty() {
        stripped.to_owned()
    } else if trimmed.len() == 2 && trimmed.as_bytes()[1] == b':' {
        format!("{trimmed}\\")
    } else {
        trimmed.to_owned()
    }
}

fn repo_display_name(path: &str) -> String {
    path.split(['/', '\\'])
        .rfind(|s| !s.is_empty())
        .unwrap_or(path)
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_parent_is_the_deepest_shared_folder_and_never_a_bare_drive() {
        let parent = |paths: &[&str]| common_parent(paths.iter().map(Path::new));
        assert_eq!(
            parent(&[r"C:\Work\Games\a", r"c:\work\Games\b\c"]),
            Some(PathBuf::from(r"C:\Work\Games"))
        );
        assert_eq!(parent(&[r"C:\Work\solo"]), Some(PathBuf::from(r"C:\Work")));
        assert_eq!(parent(&[r"C:\Work\a", r"C:\Other\b"]), None);
        assert_eq!(parent(&[r"C:\Work\a", r"D:\Work\b"]), None);
    }

    #[test]
    fn detect_unity_project_root_and_subdir() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(!is_unity_project(tmp.path()));

        let nested = tmp.path().join("UnityClient/ProjectSettings");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(
            nested.join("ProjectVersion.txt"),
            "m_EditorVersion: 6000.0.1f1",
        )
        .unwrap();
        assert!(is_unity_project(tmp.path()));
    }

    #[test]
    fn backup_recovery_restores_library_json_across_restarts() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("library.json");
        let repo_dir = tmp.path().join("game");
        std::fs::create_dir_all(&repo_dir).unwrap();

        let store = LibraryStore::load(file.clone()).unwrap();
        store
            .add_repos(&[AddRepoEntry {
                path: repo_dir.to_string_lossy().into_owned(),
                folder_path: None,
                name: None,
            }])
            .unwrap();
        // Second save copies the first valid library.json into library.json.bak.
        store.create_folder("Studio", None).unwrap();
        drop(store);

        assert!(file.with_extension("json.bak").is_file());
        std::fs::write(&file, b"{corrupt").unwrap();

        // First load recovers from backup and restores library.json without saving.
        let recovered = LibraryStore::load(file.clone()).unwrap();
        assert_eq!(recovered.snapshot().unwrap().state.repos.len(), 1);
        assert!(file.with_extension("json.corrupt").is_file());
        assert!(file.is_file());
        drop(recovered);

        // Second load must still see the repo (not an empty library).
        let reopened = LibraryStore::load(file).unwrap();
        assert_eq!(reopened.snapshot().unwrap().state.repos.len(), 1);
    }

    #[test]
    fn a_library_whose_lock_cant_be_had_still_opens() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("library.json");
        let store = LibraryStore::load(file.clone()).unwrap();
        store.create_folder("Studio", None).unwrap();
        drop(store);

        // A folder in the lock's place fails at once, as a held lock does after its wait.
        let lock = file.with_extension("lock");
        std::fs::remove_file(&lock).unwrap();
        std::fs::create_dir(&lock).unwrap();
        let opened = LibraryStore::open(file).snapshot().unwrap();
        assert_eq!(opened.state.folders.len(), 1);
    }
}
