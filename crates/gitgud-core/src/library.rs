use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use gix::remote::Direction;
use serde::{Deserialize, Serialize};

use crate::atomic_file::write_atomic;
use crate::branches::count_only_in;
use crate::remote_url::HostKind;
use crate::repo::{self, Error, Repo, Status, read_err};

/// Maximum depth visited by [`scan_folder`].
pub const DEFAULT_SCAN_DEPTH: usize = 5;

const MAX_UNDO: usize = 100;
const REFRESH_THREADS: usize = 8;
const MAX_SCAN_DIRS: usize = 50_000;

/// Folder in the Library sidebar tree (R3-A, nested freely, one folder per repo).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryFolder {
    pub id: String,
    pub name: String,
    pub parent_id: Option<String>,
    pub order: usize,
}

/// Cached local-only repository summary shown in the Library table (R3 Q4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenTabState {
    pub open_paths: Vec<String>,
    pub active_path: Option<String>,
}

/// Persistent Library configuration stored as JSON.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibrarySnapshot {
    #[serde(flatten)]
    pub state: LibraryState,
    pub undo_action: Option<String>,
    pub redo_action: Option<String>,
}

/// Input entry for [`LibraryStore::add_repos`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddRepoEntry {
    pub path: String,
    pub folder_path: Option<String>,
    pub name: Option<String>,
}

/// Repository discovered during [`scan_folder`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScannedRepo {
    pub name: String,
    pub path: String,
    pub already_in_library: bool,
}

/// Directory group returned by [`scan_folder`] (R3 state 3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanGroup {
    pub dir: String,
    pub suggested_folder: String,
    pub repos: Vec<ScannedRepo>,
}

/// Full result of [`scan_folder`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoneRepo {
    pub id: String,
    pub name: String,
    pub path: String,
}

#[derive(Debug, Clone)]
struct RepoUndoEntry {
    id: String,
    name: String,
    path: String,
    folder_id: Option<String>,
    pinned: bool,
    order: usize,
}

#[derive(Debug, Clone)]
struct UndoSnapshot {
    action: String,
    folders: Vec<LibraryFolder>,
    repos: Vec<RepoUndoEntry>,
}

struct StoreInner {
    state: LibraryState,
    undo_stack: Vec<UndoSnapshot>,
    redo_stack: Vec<UndoSnapshot>,
    next_id: u64,
    /// The tabs changed since the last save; see [`LibraryStore::flush`].
    tabs_unsaved: bool,
}

enum HistoryRollback {
    None,
    PushedUndo {
        evicted: Option<UndoSnapshot>,
        prev_redo: Vec<UndoSnapshot>,
    },
    SwappedUndo {
        restored: UndoSnapshot,
    },
    SwappedRedo {
        restored: UndoSnapshot,
    },
}

/// Thread-safe, disk-backed Library store with in-memory Library undo/redo.
pub struct LibraryStore {
    file: PathBuf,
    /// Why `file` couldn't be read: every call answers it, and nothing is ever written over the file.
    broken: Option<String>,
    inner: Mutex<StoreInner>,
    write_lock: Mutex<()>,
    backed_up: AtomicBool,
}

impl LibraryStore {
    /// Loads the Library from `file`, or initializes an empty store if missing.
    ///
    /// # Errors
    /// [`Error::Read`] when `file` exists but cannot be read or parsed.
    pub fn load(file: PathBuf) -> Result<Self, Error> {
        let state = load_state(&file)?;
        Ok(Self::with_state(file, state, None))
    }

    /// [`LibraryStore::load`], except that a file it can't read gives a store whose every call
    /// answers why, so the app still starts and says so.
    #[must_use]
    pub fn open(file: PathBuf) -> Self {
        match load_state(&file) {
            Ok(state) => Self::with_state(file, state, None),
            Err(e) => {
                eprintln!("gitgud: {e}");
                Self::with_state(file, LibraryState::default(), Some(e.to_string()))
            }
        }
    }

    fn with_state(file: PathBuf, state: LibraryState, broken: Option<String>) -> Self {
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
            backed_up: AtomicBool::new(false),
        }
    }

    /// The file the Library is kept in.
    #[must_use]
    pub fn file(&self) -> &Path {
        &self.file
    }

    /// Current Library snapshot with undo/redo labels.
    ///
    /// # Errors
    /// [`Error::Read`] if the internal lock is poisoned.
    pub fn snapshot(&self) -> Result<LibrarySnapshot, Error> {
        let guard = self.lock()?;
        Ok(make_snapshot(&guard))
    }

    /// Registered repository paths currently in the Library.
    ///
    /// # Errors
    /// [`Error::Read`] if the internal lock is poisoned.
    pub fn existing_paths(&self) -> Result<Vec<String>, Error> {
        let guard = self.lock()?;
        Ok(guard.state.repos.iter().map(|r| r.path.clone()).collect())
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
        self.mutate_snapshot(|guard| {
            let before = capture_undo("", &guard.state);
            let added = insert_repos(guard, entries);
            if added > 0 {
                let label = if added == 1 {
                    "Add repository".to_owned()
                } else {
                    format!("Add {added} repositories")
                };
                return Ok((true, push_undo(guard, label, before)));
            }
            Ok((false, HistoryRollback::None))
        })
    }

    /// Removes a repository from the Library without touching files on disk.
    ///
    /// # Errors
    /// [`Error::Refused`] when `id` is unknown, [`Error::Read`] when writing fails.
    pub fn remove_repo(&self, id: &str) -> Result<LibrarySnapshot, Error> {
        self.mutate_snapshot(|guard| {
            let Some(pos) = guard.state.repos.iter().position(|r| r.id == id) else {
                return Err(Error::Refused("repository is not in the library".into()));
            };
            let removed_name = guard.state.repos[pos].name.clone();
            let before = capture_undo("", &guard.state);
            drop_repo_at(guard, pos);
            let rb = push_undo(guard, format!("Remove {removed_name}"), before);
            Ok((true, rb))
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
        self.mutate_snapshot(|guard| {
            let before = capture_undo("", &guard.state);
            let mut removed = 0usize;
            for id in remove_ids {
                if let Some(pos) = guard.state.repos.iter().position(|r| &r.id == id) {
                    drop_repo_at(guard, pos);
                    removed += 1;
                }
            }
            let added = insert_repos(guard, entries);
            if added + removed == 0 {
                return Ok((false, HistoryRollback::None));
            }
            let label = match (added, removed) {
                (1, 0) => "Add repository".to_owned(),
                (a, 0) => format!("Add {a} repositories"),
                (0, 1) => "Remove 1 repository".to_owned(),
                (0, r) => format!("Remove {r} repositories"),
                (a, r) => format!("Rescan: add {a}, remove {r}"),
            };
            let rb = push_undo(guard, label, before);
            Ok((true, rb))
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
        self.mutate_snapshot(|guard| {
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
            let Some(idx) = guard.state.repos.iter().position(|r| r.id == id) else {
                return Err(Error::Refused("repository is not in the library".into()));
            };
            let before = capture_undo("", &guard.state);
            let old_path = guard.state.repos[idx].path.clone();
            let old_key = path_key(&old_path);
            let old_default_name = repo_display_name(&old_path);
            guard.state.repos[idx].path = canonical.clone();
            if guard.state.repos[idx].name == old_default_name {
                guard.state.repos[idx].name = repo_display_name(&canonical);
            }
            guard.state.repos[idx].cached = Some(summary);
            for p in &mut guard.state.tabs.open_paths {
                if path_key(p) == old_key {
                    *p = canonical.clone();
                }
            }
            if guard
                .state
                .tabs
                .active_path
                .as_deref()
                .is_some_and(|p| path_key(p) == old_key)
            {
                guard.state.tabs.active_path = Some(canonical);
            }
            let label = format!("Locate {}", guard.state.repos[idx].name);
            let rb = push_undo(guard, label, before);
            Ok((true, rb))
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
        self.mutate_snapshot(|guard| {
            if let Some(ref fid) = folder_id
                && !guard.state.folders.iter().any(|f| &f.id == fid)
            {
                return Err(Error::Refused("target folder does not exist".into()));
            }
            let Some(pos) = guard.state.repos.iter().position(|r| r.id == id) else {
                return Err(Error::Refused("repository is not in the library".into()));
            };
            let before = capture_undo("", &guard.state);
            let prev_folder = guard.state.repos[pos].folder_id.clone();
            let name = guard.state.repos[pos].name.clone();
            guard.state.repos[pos].folder_id = folder_id.clone();
            let order_changed = reorder_siblings(
                &mut guard.state.repos,
                |r| &r.id,
                |r| r.folder_id.as_deref(),
                |r| &mut r.order,
                |r| r.name.to_lowercase(),
                folder_id.as_deref(),
                id,
                order,
            );
            if prev_folder == folder_id && !order_changed {
                return Ok((false, HistoryRollback::None));
            }
            let rb = push_undo(guard, format!("Move {name}"), before);
            Ok((true, rb))
        })
    }

    /// Pins or unpins a repository in the Library.
    ///
    /// # Errors
    /// [`Error::Refused`] if `id` is unknown.
    pub fn pin_repo(&self, id: &str, pinned: bool) -> Result<LibrarySnapshot, Error> {
        self.mutate_snapshot(|guard| {
            let Some(pos) = guard.state.repos.iter().position(|r| r.id == id) else {
                return Err(Error::Refused("repository is not in the library".into()));
            };
            if guard.state.repos[pos].pinned == pinned {
                return Ok((false, HistoryRollback::None));
            }
            let before = capture_undo("", &guard.state);
            let name = guard.state.repos[pos].name.clone();
            guard.state.repos[pos].pinned = pinned;
            let label = if pinned {
                format!("Pin {name}")
            } else {
                format!("Unpin {name}")
            };
            let rb = push_undo(guard, label, before);
            Ok((true, rb))
        })
    }

    /// Updates `last_opened` when a repository is opened in a tab.
    ///
    /// # Errors
    /// [`Error::Read`] when writing fails.
    pub fn touch_repo(&self, path: &str) -> Result<(), Error> {
        let key = path_key(&display_path(Path::new(path)));
        self.mutate(|guard| {
            if let Some(repo) = guard
                .state
                .repos
                .iter_mut()
                .find(|r| path_key(&r.path) == key)
            {
                repo.last_opened = Some(now_secs());
                Ok((true, HistoryRollback::None, ()))
            } else {
                Ok((false, HistoryRollback::None, ()))
            }
        })
    }

    /// Creates a new folder under `parent_id` (or root when `None`).
    ///
    /// # Errors
    /// [`Error::Refused`] when `name` is empty or `parent_id` is missing.
    pub fn create_folder(
        &self,
        name: &str,
        parent_id: Option<String>,
    ) -> Result<LibrarySnapshot, Error> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(Error::Refused("folder name can't be empty".into()));
        }
        self.mutate_snapshot(|guard| {
            if let Some(ref pid) = parent_id
                && !guard.state.folders.iter().any(|f| &f.id == pid)
            {
                return Err(Error::Refused("parent folder does not exist".into()));
            }
            let before = capture_undo("", &guard.state);
            let id_num = alloc_id(&mut guard.next_id);
            let order = guard
                .state
                .folders
                .iter()
                .filter(|f| f.parent_id == parent_id)
                .map(|f| f.order)
                .max()
                .map_or(0, |m| m + 1);
            guard.state.folders.push(LibraryFolder {
                id: format!("f-{id_num}"),
                name: trimmed.to_owned(),
                parent_id,
                order,
            });
            let rb = push_undo(guard, format!("Create folder {trimmed}"), before);
            Ok((true, rb))
        })
    }

    /// Renames an existing folder.
    ///
    /// # Errors
    /// [`Error::Refused`] when `new_name` is empty or `id` doesn't exist.
    pub fn rename_folder(&self, id: &str, new_name: &str) -> Result<LibrarySnapshot, Error> {
        let trimmed = new_name.trim();
        if trimmed.is_empty() {
            return Err(Error::Refused("folder name can't be empty".into()));
        }
        self.mutate_snapshot(|guard| {
            let Some(pos) = guard.state.folders.iter().position(|f| f.id == id) else {
                return Err(Error::Refused("folder does not exist".into()));
            };
            if guard.state.folders[pos].name == trimmed {
                return Ok((false, HistoryRollback::None));
            }
            let before = capture_undo("", &guard.state);
            let old = guard.state.folders[pos].name.clone();
            guard.state.folders[pos].name = trimmed.to_owned();
            let rb = push_undo(guard, format!("Rename {old} to {trimmed}"), before);
            Ok((true, rb))
        })
    }

    /// Deletes a folder and re-parents its child folders and repos to its parent.
    ///
    /// # Errors
    /// [`Error::Refused`] if `id` doesn't exist.
    pub fn delete_folder(&self, id: &str) -> Result<LibrarySnapshot, Error> {
        self.mutate_snapshot(|guard| {
            let Some(pos) = guard.state.folders.iter().position(|f| f.id == id) else {
                return Err(Error::Refused("folder does not exist".into()));
            };
            let before = capture_undo("", &guard.state);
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
            normalize_orders(
                &mut guard.state.folders,
                |f| f.parent_id.as_deref(),
                |f| &mut f.order,
                |f| f.name.to_lowercase(),
                removed.parent_id.as_deref(),
            );
            normalize_orders(
                &mut guard.state.repos,
                |r| r.folder_id.as_deref(),
                |r| &mut r.order,
                |r| r.name.to_lowercase(),
                removed.parent_id.as_deref(),
            );
            let rb = push_undo(guard, format!("Delete folder {}", removed.name), before);
            Ok((true, rb))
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
        self.mutate_snapshot(|guard| {
            if parent_id.as_deref() == Some(id) {
                return Err(Error::Refused("cannot move a folder inside itself".into()));
            }
            if let Some(ref pid) = parent_id {
                if !guard.state.folders.iter().any(|f| &f.id == pid) {
                    return Err(Error::Refused("target folder does not exist".into()));
                }
                if is_descendant(&guard.state.folders, id, pid) {
                    return Err(Error::Refused(
                        "cannot move a folder inside its own subfolder".into(),
                    ));
                }
            }
            let Some(pos) = guard.state.folders.iter().position(|f| f.id == id) else {
                return Err(Error::Refused("folder does not exist".into()));
            };
            let before = capture_undo("", &guard.state);
            let prev_parent = guard.state.folders[pos].parent_id.clone();
            let name = guard.state.folders[pos].name.clone();
            guard.state.folders[pos].parent_id = parent_id.clone();
            let order_changed = reorder_siblings(
                &mut guard.state.folders,
                |f| &f.id,
                |f| f.parent_id.as_deref(),
                |f| &mut f.order,
                |f| f.name.to_lowercase(),
                parent_id.as_deref(),
                id,
                order,
            );
            if prev_parent == parent_id && !order_changed {
                return Ok((false, HistoryRollback::None));
            }
            let rb = push_undo(guard, format!("Move folder {name}"), before);
            Ok((true, rb))
        })
    }

    /// Keeps the open tab list and active tab for restoring on next launch. They reach the disk
    /// with the next save, or [`LibraryStore::flush`].
    ///
    /// # Errors
    /// [`Error::Read`] when the Library couldn't be read.
    pub fn save_tabs(&self, tabs: OpenTabState) -> Result<LibrarySnapshot, Error> {
        let _writer = self.lock_write()?;
        let mut guard = self.lock()?;
        if guard.state.tabs != tabs {
            guard.state.tabs = tabs;
            guard.tabs_unsaved = true;
        }
        Ok(make_snapshot(&guard))
    }

    /// Writes tabs that changed since the last save.
    ///
    /// # Errors
    /// [`Error::Read`] when writing fails.
    pub fn flush(&self) -> Result<(), Error> {
        let _writer = self.lock_write()?;
        let state = {
            let guard = self.lock()?;
            if !guard.tabs_unsaved {
                return Ok(());
            }
            guard.state.clone()
        };
        self.save(&state)
    }

    /// Undoes the last Library mutation (folder or repo change).
    ///
    /// # Errors
    /// [`Error::Refused`] when there is nothing to undo.
    pub fn undo(&self) -> Result<LibrarySnapshot, Error> {
        self.apply_history(true)
    }

    /// Redoes the last undone Library mutation.
    ///
    /// # Errors
    /// [`Error::Refused`] when there is nothing to redo.
    pub fn redo(&self) -> Result<LibrarySnapshot, Error> {
        self.apply_history(false)
    }

    fn apply_history(&self, is_undo: bool) -> Result<LibrarySnapshot, Error> {
        self.mutate_snapshot(|guard| {
            let entry = if is_undo {
                guard.undo_stack.pop()
            } else {
                guard.redo_stack.pop()
            }
            .ok_or_else(|| {
                Error::Refused(if is_undo {
                    "nothing to undo in Library".into()
                } else {
                    "nothing to redo in Library".into()
                })
            })?;
            let rollback = if is_undo {
                HistoryRollback::SwappedUndo {
                    restored: entry.clone(),
                }
            } else {
                HistoryRollback::SwappedRedo {
                    restored: entry.clone(),
                }
            };
            let inverse = capture_undo(&entry.action, &guard.state);
            if is_undo {
                guard.redo_stack.push(inverse);
            } else {
                guard.undo_stack.push(inverse);
            }
            restore_snapshot(&mut guard.state, entry);
            Ok((true, rollback))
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

        let results: Mutex<Vec<Option<RepoSummary>>> = Mutex::new(vec![None; targets.len()]);
        let next = AtomicUsize::new(0);
        let workers = targets.len().clamp(1, REFRESH_THREADS);
        std::thread::scope(|s| {
            for _ in 0..workers {
                s.spawn(|| {
                    loop {
                        let idx = next.fetch_add(1, Ordering::Relaxed);
                        if idx >= targets.len() {
                            break;
                        }
                        let (ref raw_path, prev) = targets[idx];
                        let path = Path::new(raw_path);
                        let summary = match open_at(path) {
                            Some((repo, status)) => summary_of(path, &repo, Some(&status), prev),
                            None => inspect_repo_summary(path, prev),
                        };
                        if let Ok(mut out) = results.lock() {
                            out[idx] = Some(summary);
                        }
                    }
                });
            }
        });

        let summaries: Vec<RepoSummary> = results
            .into_inner()
            .unwrap_or_default()
            .into_iter()
            .flatten()
            .collect();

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
            Ok((updated, HistoryRollback::None, ()))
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
                let Some(repo) = guard
                    .state
                    .repos
                    .iter_mut()
                    .find(|r| path_key(&r.path) == key)
                else {
                    return Ok((false, HistoryRollback::None, true));
                };
                let existing = repo.cached.take().or_else(|| fallback_summary.take());
                let Some(mut summary) = existing else {
                    return Ok((false, HistoryRollback::None, false));
                };
                summary.locks_held = locks_held;
                summary.locks_checked_at = checked_at;
                repo.cached = Some(summary);
                Ok((true, HistoryRollback::None, true))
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
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
        self.update_cached_locks(root.to_string_lossy().as_ref(), ours_count, Some(now))
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, StoreInner>, Error> {
        if let Some(why) = &self.broken {
            return Err(Error::Read(why.clone()));
        }
        self.inner
            .lock()
            .map_err(|_| Error::Read("library lock poisoned".into()))
    }

    fn lock_write(&self) -> Result<std::sync::MutexGuard<'_, ()>, Error> {
        self.write_lock
            .lock()
            .map_err(|_| Error::Read("library lock poisoned".into()))
    }

    fn mutate<T>(
        &self,
        f: impl FnOnce(&mut StoreInner) -> Result<(bool, HistoryRollback, T), Error>,
    ) -> Result<T, Error> {
        let _writer = self.lock_write()?;
        let (saved_state, saved_next_id, rollback, changed, val, to_save) = {
            let mut guard = self.lock()?;
            let saved_state = guard.state.clone();
            let saved_next_id = guard.next_id;
            match f(&mut guard) {
                Ok((changed, rollback, val)) => {
                    let to_save = changed.then(|| guard.state.clone());
                    (saved_state, saved_next_id, rollback, changed, val, to_save)
                }
                Err(e) => {
                    guard.state = saved_state;
                    guard.next_id = saved_next_id;
                    return Err(e);
                }
            }
        };
        if !changed {
            return Ok(val);
        }
        if let Some(state) = to_save
            && let Err(err) = self.save(&state)
        {
            if let Ok(mut guard) = self.lock() {
                guard.state = saved_state;
                guard.next_id = saved_next_id;
                apply_rollback(&mut guard, rollback);
            }
            return Err(err);
        }
        Ok(val)
    }

    /// Writes `state`. The first save over an existing file copies it to its backup before.
    fn save(&self, state: &LibraryState) -> Result<(), Error> {
        let data = serde_json::to_vec_pretty(state)
            .map_err(|e| Error::Read(format!("serialize library: {e}")))?;
        if !self.backed_up.load(Ordering::Relaxed) {
            match std::fs::read(&self.file) {
                Ok(existing) => {
                    write_atomic(&backup_file(&self.file), &existing, true).map_err(read_err)?;
                    self.backed_up.store(true, Ordering::Relaxed);
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(read_err(e)),
            }
        }
        write_atomic(&self.file, &data, true).map_err(read_err)?;
        self.lock()?.tabs_unsaved = false;
        Ok(())
    }

    fn mutate_snapshot(
        &self,
        f: impl FnOnce(&mut StoreInner) -> Result<(bool, HistoryRollback), Error>,
    ) -> Result<LibrarySnapshot, Error> {
        self.mutate(|guard| {
            let (changed, rollback) = f(guard)?;
            Ok((changed, rollback, make_snapshot(guard)))
        })
    }
}

/// Checks whether `root` is a Unity project (`ProjectSettings/ProjectVersion.txt` at the root
/// or one level down).
#[must_use]
pub fn is_unity_project(root: &Path) -> bool {
    crate::unity::find_unity_root(root).is_some()
}

/// Computes a repository summary using only local files and `gix` (never network).
#[must_use]
pub fn inspect_repo_summary(path: &Path, prev_locks: Option<(usize, Option<i64>)>) -> RepoSummary {
    let Ok(repo) = repo::open(path) else {
        let (locks_held, locks_checked_at) = prev_locks.unwrap_or((0, None));
        return RepoSummary {
            path: display_path(path),
            missing: true,
            branch: None,
            detached: false,
            dirty_count: 0,
            untracked_count: 0,
            ahead: 0,
            behind: 0,
            fetched_at: None,
            locks_held,
            locks_checked_at,
            last_activity: None,
            host: HostKind::None,
            is_unity: is_unity_project(path),
            checked_at: now_secs(),
        };
    };
    summary_of(path, &repo, repo.status().ok().as_ref(), prev_locks)
}

fn summary_of(
    path: &Path,
    repo: &Repo,
    status: Option<&Status>,
    prev_locks: Option<(usize, Option<i64>)>,
) -> RepoSummary {
    let (locks_held, locks_checked_at) = prev_locks.unwrap_or((0, None));
    let (branch, detached) = match status.map(|s| &s.head) {
        Some(repo::Head::Branch { name } | repo::Head::Unborn { name }) => {
            (Some(name.clone()), false)
        }
        Some(repo::Head::Detached { id }) => (Some(id.clone()), true),
        None => (None, false),
    };
    let entries = status.map_or(&[][..], |s| &s.entries[..]);
    let dirty_count = entries.len();
    let untracked_count = entries
        .iter()
        .filter(|e| e.kind == repo::EntryKind::Untracked)
        .count();

    let gix_repo = repo.gix();
    let (ahead, behind) = local_head_ahead_behind(&gix_repo);
    let fetched_at = std::fs::metadata(gix_repo.common_dir().join("FETCH_HEAD"))
        .and_then(|m| m.modified())
        .ok()
        .and_then(system_time_secs);
    let last_activity = gix_repo
        .head_commit()
        .ok()
        .and_then(|c| c.committer().ok().map(|sig| sig.seconds()));
    let host = repo.primary_host();
    let is_unity = is_unity_project(repo.root());

    RepoSummary {
        path: display_path(path),
        missing: false,
        branch,
        detached,
        dirty_count,
        untracked_count,
        ahead,
        behind,
        fetched_at,
        locks_held,
        locks_checked_at,
        last_activity,
        host,
        is_unity,
        checked_at: now_secs(),
    }
}

/// Scans `root` up to `max_depth` directories deep for git repositories, grouping by parent
/// folder and suggesting nested folder names from the disk layout.
///
/// # Errors
/// [`Error::Refused`] if `root` doesn't exist or isn't a directory.
pub fn scan_folder(
    root: &Path,
    existing_paths: &[String],
    max_depth: usize,
) -> Result<ScanResult, Error> {
    if !root.is_dir() {
        return Err(Error::Refused(format!(
            "{} is not an existing folder",
            root.display()
        )));
    }
    let started = Instant::now();
    let canon_root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let root_display = display_path(&canon_root);
    let existing: HashSet<String> = existing_paths.iter().map(|p| path_key(p)).collect();

    let found_repos: Mutex<Vec<(String, ScannedRepo)>> = Mutex::new(Vec::new());
    let queue_state = (
        Mutex::new((vec![(canon_root.clone(), 0usize)], 0usize)),
        std::sync::Condvar::new(),
    );
    let visited_dirs = AtomicUsize::new(0);

    std::thread::scope(|s| {
        for _ in 0..REFRESH_THREADS {
            let existing = &existing;
            let found_repos = &found_repos;
            let root_display = &root_display;
            let (q_lock, cv) = &queue_state;
            let visited_dirs = &visited_dirs;
            s.spawn(move || {
                loop {
                    let (dir, depth) = {
                        let mut q = q_lock
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        loop {
                            if let Some(item) = q.0.pop() {
                                q.1 += 1;
                                break item;
                            }
                            if q.1 == 0 {
                                return;
                            }
                            q = cv
                                .wait(q)
                                .unwrap_or_else(std::sync::PoisonError::into_inner);
                        }
                    };

                    if dir.join(".git").exists() {
                        let repo_path = display_path(&dir);
                        let already = existing.contains(&path_key(&repo_path));
                        let name = repo_display_name(&repo_path);
                        let parent = dir
                            .parent()
                            .map_or_else(|| root_display.clone(), display_path);
                        found_repos
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .push((
                                parent,
                                ScannedRepo {
                                    name,
                                    path: repo_path,
                                    already_in_library: already,
                                },
                            ));
                    } else if depth < max_depth
                        && visited_dirs.fetch_add(1, Ordering::Relaxed) < MAX_SCAN_DIRS
                        && let Ok(entries) = std::fs::read_dir(&dir)
                    {
                        let mut children = Vec::new();
                        for entry in entries.flatten() {
                            let Ok(ft) = entry.file_type() else {
                                continue;
                            };
                            if !ft.is_dir() || ft.is_symlink() {
                                continue;
                            }
                            let name = entry.file_name();
                            if should_skip_scan_dir(&name.to_string_lossy()) {
                                continue;
                            }
                            children.push((entry.path(), depth + 1));
                        }
                        if !children.is_empty() {
                            let mut q = q_lock
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner);
                            q.0.extend(children);
                            cv.notify_all();
                        }
                    }

                    let mut q = q_lock
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    q.1 -= 1;
                    if q.0.is_empty() && q.1 == 0 {
                        cv.notify_all();
                    }
                }
            });
        }
    });

    let mut by_dir: BTreeMap<String, Vec<ScannedRepo>> = BTreeMap::new();
    for (parent, repo) in found_repos.into_inner().unwrap_or_default() {
        by_dir.entry(parent).or_default().push(repo);
    }

    let mut total_found = 0usize;
    let mut groups: Vec<ScanGroup> = by_dir
        .into_iter()
        .map(|(dir, mut repos)| {
            repos.sort_by_key(|a| a.name.to_lowercase());
            total_found += repos.len();
            let suggested = suggest_folder_name(Path::new(&root_display), Path::new(&dir));
            ScanGroup {
                dir,
                suggested_folder: suggested,
                repos,
            }
        })
        .collect();
    groups.sort_by_key(|a| a.dir.to_lowercase());

    let elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    Ok(ScanResult {
        root: root_display,
        total_found,
        elapsed_ms,
        groups,
        gone: Vec::new(),
    })
}

fn local_head_ahead_behind(repo: &gix::Repository) -> (u32, u32) {
    let Ok(Some(mut head_ref)) = repo.head_ref() else {
        return (0, 0);
    };
    let Ok(tip) = head_ref.peel_to_id().map(|id| id.detach()) else {
        return (0, 0);
    };
    let Some(Ok(upstream_ref)) =
        repo.branch_remote_tracking_ref_name(head_ref.name(), Direction::Fetch)
    else {
        return (0, 0);
    };
    let Ok(Some(mut u)) = repo.try_find_reference(upstream_ref.as_ref()) else {
        return (0, 0);
    };
    let Ok(up) = u.peel_to_id().map(|id| id.detach()) else {
        return (0, 0);
    };
    let ahead = count_only_in(repo, tip, up).unwrap_or(0);
    let behind = count_only_in(repo, up, tip).unwrap_or(0);
    (ahead, behind)
}

fn should_skip_scan_dir(name: &str) -> bool {
    const SKIP: &[&str] = &[
        ".git",
        "node_modules",
        "target",
        "Library",
        "Temp",
        "obj",
        "bin",
        ".vs",
        ".venv",
        "$RECYCLE.BIN",
        "System Volume Information",
        "AppData",
        "Builds",
        "Windows",
        "Program Files",
        "Program Files (x86)",
        "ProgramData",
    ];
    name.starts_with('.')
        || SKIP.iter().any(|s| {
            if cfg!(windows) {
                name.eq_ignore_ascii_case(s)
            } else {
                name == *s
            }
        })
}

fn suggest_folder_name(root: &Path, group_dir: &Path) -> String {
    let root_name = root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty());
    let Ok(rel) = group_dir.strip_prefix(root) else {
        return repo_display_name(&display_path(group_dir));
    };
    let mut parts: Vec<String> = Vec::new();
    if let Some(rn) = root_name {
        parts.push(rn);
    }
    for comp in rel.components() {
        if let std::path::Component::Normal(s) = comp {
            parts.push(s.to_string_lossy().into_owned());
        }
    }
    if parts.is_empty() {
        "Repositories".to_owned()
    } else {
        parts.join(" / ")
    }
}

/// Adds `entries` not already in the Library; returns how many were added.
fn insert_repos(guard: &mut StoreInner, entries: &[AddRepoEntry]) -> usize {
    let mut known: HashSet<String> = guard
        .state
        .repos
        .iter()
        .map(|r| path_key(&r.path))
        .collect();
    let mut added = 0usize;
    for entry in entries {
        let normalized = display_path(Path::new(&entry.path));
        let key = path_key(&normalized);
        if key.is_empty() || !known.insert(key) {
            continue;
        }
        let folder_id = entry
            .folder_path
            .as_deref()
            .and_then(|fp| ensure_folder_path(guard, fp));
        let id_num = alloc_id(&mut guard.next_id);
        let name = entry
            .name
            .as_deref()
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| repo_display_name(&normalized));
        let order = guard
            .state
            .repos
            .iter()
            .filter(|r| r.folder_id == folder_id)
            .map(|r| r.order)
            .max()
            .map_or(0, |m| m + 1);
        guard.state.repos.push(LibraryRepo {
            id: format!("r-{id_num}"),
            name,
            path: normalized,
            folder_id,
            pinned: false,
            order,
            last_opened: None,
            cached: None,
        });
        added += 1;
    }
    added
}

/// Removes the repository at `pos` and closes its saved tab.
fn drop_repo_at(guard: &mut StoreInner, pos: usize) {
    let removed_key = path_key(&guard.state.repos.remove(pos).path);
    let tabs = &mut guard.state.tabs;
    tabs.open_paths.retain(|p| path_key(p) != removed_key);
    if tabs
        .active_path
        .as_deref()
        .is_some_and(|p| path_key(p) == removed_key)
    {
        tabs.active_path = None;
    }
}

/// `"Studio / VR"` for folder `VR` inside `Studio`, the form [`ensure_folder_path`] reads.
fn folder_label(folders: &[LibraryFolder], folder_id: &str) -> String {
    let mut names = Vec::new();
    let mut cur = Some(folder_id);
    while let Some(id) = cur
        && names.len() <= folders.len()
    {
        let Some(f) = folders.iter().find(|f| f.id == id) else {
            break;
        };
        names.push(f.name.as_str());
        cur = f.parent_id.as_deref();
    }
    names.reverse();
    names.join(" / ")
}

/// The deepest folder containing the parent folder of every path in `repos`.
fn common_parent<'a>(repos: impl Iterator<Item = &'a Path>) -> Option<PathBuf> {
    let mut common: Option<Vec<std::path::Component<'a>>> = None;
    for repo in repos {
        let parts: Vec<_> = repo.parent()?.components().collect();
        common = Some(match common {
            None => parts,
            Some(prev) => prev
                .into_iter()
                .zip(parts)
                .take_while(|(a, b)| {
                    path_key(&a.as_os_str().to_string_lossy())
                        == path_key(&b.as_os_str().to_string_lossy())
                })
                .map(|(a, _)| a)
                .collect(),
        });
    }
    let common = common?;
    // Sharing only a drive (or `/`) means the repositories have nothing in common to rescan.
    if !common
        .iter()
        .any(|c| matches!(c, std::path::Component::Normal(_)))
    {
        return None;
    }
    Some(common.into_iter().collect())
}

fn ensure_folder_path(guard: &mut StoreInner, folder_path: &str) -> Option<String> {
    let mut parent: Option<String> = None;
    for raw in folder_path.split('/') {
        let name = raw.trim();
        if name.is_empty() {
            continue;
        }
        if let Some(existing) = guard
            .state
            .folders
            .iter()
            .find(|f| f.parent_id == parent && f.name.eq_ignore_ascii_case(name))
        {
            parent = Some(existing.id.clone());
            continue;
        }
        let id = format!("f-{}", alloc_id(&mut guard.next_id));
        let order = guard
            .state
            .folders
            .iter()
            .filter(|f| f.parent_id == parent)
            .map(|f| f.order)
            .max()
            .map_or(0, |m| m + 1);
        guard.state.folders.push(LibraryFolder {
            id: id.clone(),
            name: name.to_owned(),
            parent_id: parent.clone(),
            order,
        });
        parent = Some(id);
    }
    parent
}

fn is_descendant(folders: &[LibraryFolder], ancestor_id: &str, candidate_id: &str) -> bool {
    let mut cur = Some(candidate_id);
    let mut hops = 0usize;
    while let Some(id) = cur {
        if id == ancestor_id {
            return true;
        }
        hops += 1;
        if hops > folders.len() {
            break;
        }
        cur = folders
            .iter()
            .find(|f| f.id == id)
            .and_then(|f| f.parent_id.as_deref());
    }
    false
}

#[allow(clippy::too_many_arguments)]
fn reorder_siblings<T>(
    items: &mut [T],
    id_of: impl Fn(&T) -> &str,
    parent_of: impl Fn(&T) -> Option<&str>,
    order_mut: impl Fn(&mut T) -> &mut usize,
    sort_name: impl Fn(&T) -> String,
    target_parent: Option<&str>,
    moved_id: &str,
    target_order: usize,
) -> bool {
    let mut siblings: Vec<usize> = items
        .iter()
        .enumerate()
        .filter(|(_, item)| parent_of(item) == target_parent && id_of(item) != moved_id)
        .map(|(i, _)| i)
        .collect();
    siblings.sort_by_key(|&i| (*order_mut(&mut items[i]), sort_name(&items[i])));
    let Some(moved_idx) = items.iter().position(|item| id_of(item) == moved_id) else {
        return false;
    };
    let mut prev_all: Vec<usize> = items
        .iter()
        .enumerate()
        .filter(|(_, item)| parent_of(item) == target_parent)
        .map(|(i, _)| i)
        .collect();
    prev_all.sort_by_key(|&i| (*order_mut(&mut items[i]), sort_name(&items[i])));
    let pos = target_order.min(siblings.len());
    siblings.insert(pos, moved_idx);
    let mut changed = prev_all != siblings;
    for (order, &idx) in siblings.iter().enumerate() {
        let slot = order_mut(&mut items[idx]);
        if *slot != order {
            *slot = order;
            changed = true;
        }
    }
    changed
}

fn normalize_orders<T>(
    items: &mut [T],
    parent_of: impl Fn(&T) -> Option<&str>,
    order_mut: impl Fn(&mut T) -> &mut usize,
    sort_name: impl Fn(&T) -> String,
    target_parent: Option<&str>,
) {
    let mut siblings: Vec<usize> = items
        .iter()
        .enumerate()
        .filter(|(_, item)| parent_of(item) == target_parent)
        .map(|(i, _)| i)
        .collect();
    siblings.sort_by_key(|&i| (*order_mut(&mut items[i]), sort_name(&items[i])));
    for (order, idx) in siblings.into_iter().enumerate() {
        *order_mut(&mut items[idx]) = order;
    }
}

fn capture_undo(action: &str, state: &LibraryState) -> UndoSnapshot {
    UndoSnapshot {
        action: action.to_owned(),
        folders: state.folders.clone(),
        repos: state
            .repos
            .iter()
            .map(|r| RepoUndoEntry {
                id: r.id.clone(),
                name: r.name.clone(),
                path: r.path.clone(),
                folder_id: r.folder_id.clone(),
                pinned: r.pinned,
                order: r.order,
            })
            .collect(),
    }
}

fn restore_snapshot(state: &mut LibraryState, entry: UndoSnapshot) {
    let live: HashMap<String, (Option<i64>, Option<RepoSummary>)> = state
        .repos
        .drain(..)
        .map(|r| (r.id, (r.last_opened, r.cached)))
        .collect();
    state.folders = entry.folders;
    state.repos = entry
        .repos
        .into_iter()
        .map(|r| {
            let (last_opened, cached) = live.get(&r.id).cloned().unwrap_or((None, None));
            LibraryRepo {
                id: r.id,
                name: r.name,
                path: r.path,
                folder_id: r.folder_id,
                pinned: r.pinned,
                order: r.order,
                last_opened,
                cached,
            }
        })
        .collect();
}

fn push_undo(guard: &mut StoreInner, action: String, mut before: UndoSnapshot) -> HistoryRollback {
    before.action = action;
    guard.undo_stack.push(before);
    let evicted = (guard.undo_stack.len() > MAX_UNDO).then(|| guard.undo_stack.remove(0));
    let prev_redo = std::mem::take(&mut guard.redo_stack);
    HistoryRollback::PushedUndo { evicted, prev_redo }
}

fn apply_rollback(guard: &mut StoreInner, rollback: HistoryRollback) {
    match rollback {
        HistoryRollback::None => {}
        HistoryRollback::PushedUndo { evicted, prev_redo } => {
            guard.undo_stack.pop();
            if let Some(old) = evicted {
                guard.undo_stack.insert(0, old);
            }
            guard.redo_stack = prev_redo;
        }
        HistoryRollback::SwappedUndo { restored } => {
            guard.redo_stack.pop();
            guard.undo_stack.push(restored);
        }
        HistoryRollback::SwappedRedo { restored } => {
            guard.undo_stack.pop();
            guard.redo_stack.push(restored);
        }
    }
}

fn make_snapshot(guard: &StoreInner) -> LibrarySnapshot {
    LibrarySnapshot {
        state: guard.state.clone(),
        undo_action: guard.undo_stack.last().map(|u| u.action.clone()),
        redo_action: guard.redo_stack.last().map(|r| r.action.clone()),
    }
}

/// An earlier good library file, kept so a crash mid-save can't lose the Library.
fn backup_file(file: &Path) -> PathBuf {
    file.with_extension("json.bak")
}

/// The Library in `file`, or in its backup when `file` was left broken (a crash
/// mid-save). The broken file is kept beside it as `.corrupt`.
fn load_state(file: &Path) -> Result<LibraryState, Error> {
    let parse = |path: &Path| -> Result<LibraryState, String> {
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        serde_json::from_str(&text).map_err(|e| e.to_string())
    };
    if !file.exists() {
        return Ok(LibraryState::default());
    }
    let broken = match parse(file) {
        Ok(state) if state.version > LibraryState::default().version => {
            return Err(Error::Read(format!(
                "{} was saved by a newer gitgud (format {}); update gitgud to open it",
                file.display(),
                state.version
            )));
        }
        Ok(state) => return Ok(state),
        Err(e) => e,
    };
    let backup = backup_file(file);
    match parse(&backup) {
        Ok(state) => {
            let aside = file.with_extension("json.corrupt");
            std::fs::rename(file, &aside).map_err(read_err)?;
            eprintln!(
                "gitgud: {} was broken ({broken}); loaded its backup, kept it as {}",
                file.display(),
                aside.display()
            );
            Ok(state)
        }
        Err(_) => Err(Error::Read(format!(
            "corrupt library file {}: {broken}",
            file.display()
        ))),
    }
}

fn alloc_id(counter: &mut u64) -> u64 {
    let id = *counter;
    *counter += 1;
    id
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

/// Case-folded, slash-normalized comparison key for repository paths.
#[must_use]
pub fn path_key(path: &str) -> String {
    let s = path.trim().replace('\\', "/");
    let stripped = s.strip_prefix("//?/").unwrap_or(&s);
    let trimmed = stripped.trim_end_matches('/');
    #[cfg(windows)]
    {
        trimmed.to_ascii_lowercase()
    }
    #[cfg(not(windows))]
    {
        trimmed.to_owned()
    }
}

fn repo_display_name(path: &str) -> String {
    path.split(['/', '\\'])
        .rfind(|s| !s.is_empty())
        .unwrap_or(path)
        .to_owned()
}

fn now_secs() -> i64 {
    system_time_secs(SystemTime::now()).unwrap_or(0)
}

fn system_time_secs(t: SystemTime) -> Option<i64> {
    t.duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_key_deduplicates_slashes_and_case() {
        let a = path_key(r"\\?\C:\Work\MyRepo\");
        let b = path_key("c:/work/myrepo");
        #[cfg(windows)]
        assert_eq!(a, b);
        #[cfg(not(windows))]
        assert_ne!(a, b);
    }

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
}
