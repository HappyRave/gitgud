use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use gix::attrs::StateRef;
use gix::bstr::BStr;
use gix::diff::index::ChangeRef;
use gix::status::index_worktree::Item as WorktreeItem;
use gix::status::index_worktree::iter::Summary;
use gix::status::tree_index::TrackRenames;
use gix::status::{Item, UntrackedFiles};
use gix::worktree::stack::state::attributes::Source;
use serde::Serialize;

use crate::cache_bag::CacheBag;
use crate::reversions::Reversion;
use crate::sync::lock;

/// Reading the status of more paths than this costs more than reading all of it (87,000 files:
/// 64 paths 70 ms, 500 paths 320 ms, 2,000 paths 1.2 s, everything 330 ms).
const MAX_SPECS: usize = 400;

/// Gitignored disk files seen per repo path, cached until the next refresh.
#[derive(Default)]
pub struct IgnoredCache(pub HashMap<String, bool>);

/// An open repository with a work tree. Cheap to share across threads.
pub struct Repo {
    inner: gix::ThreadSafeRepository,
    root: PathBuf,
    lfs_objects: PathBuf,
    /// Per-feature lazy caches; see `cache_bag::CacheBag`.
    pub caches: CacheBag,
    /// Parsed `.git/index` keyed by `(file_len, modified)`.
    index_cache: Mutex<Option<(IndexStamp, Arc<gix::index::File>)>>,
}

type IndexStamp = (u64, Option<std::time::SystemTime>);

/// LFS file paths, oids, and sizes.
pub type LfsListing = Arc<Vec<(String, String, u64)>>;

/// GUID -> asset path, from one tree's `.meta` files.
pub type TreeGuids = Arc<HashMap<String, String>>;

/// Opens the repository containing `path`, walking up from a subfolder.
///
/// # Errors
/// [`Error::NotARepo`] when no repository contains `path`, [`Error::Bare`] when
/// it has no work tree.
pub fn open(path: impl AsRef<Path>) -> Result<Repo, Error> {
    let path = path.as_ref();
    let repo = gix::discover(path).map_err(|_| Error::NotARepo(path.to_owned()))?;
    let Some(root) = repo.workdir().map(Path::to_owned) else {
        return Err(Error::Bare(path.to_owned()));
    };
    Ok(Repo {
        lfs_objects: lfs_objects_dir(&repo),
        inner: repo.into_sync(),
        root,
        caches: CacheBag::default(),
        index_cache: Mutex::new(None),
    })
}

fn lfs_objects_dir(repo: &gix::Repository) -> PathBuf {
    let storage = repo
        .config_snapshot()
        .string("lfs.storage")
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty());
    // As git-lfs does: a relative folder starts at `.git`.
    repo.common_dir()
        .join(storage.as_deref().unwrap_or("lfs"))
        .join("objects")
}

impl Repo {
    /// The work tree root.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// This work tree's own git dir (`.git`, or `.git/worktrees/<name>`).
    pub fn git_dir(&self) -> PathBuf {
        self.gix().git_dir().to_owned()
    }

    /// The folder git-lfs keeps its objects in: `.git/lfs/objects` unless `lfs.storage` moved it.
    pub fn lfs_objects(&self) -> &Path {
        &self.lfs_objects
    }

    pub fn gix(&self) -> gix::Repository {
        self.inner.to_thread_local()
    }

    pub fn cached_index(&self) -> Result<Arc<gix::index::File>, Error> {
        let gix = self.gix();
        let index_path = gix.index_path();
        let meta = match std::fs::metadata(&index_path) {
            Ok(meta) => meta,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                *lock(&self.index_cache) = None;
                return Ok(Arc::new(gix::index::File::from_state(
                    gix::index::State::new(gix.object_hash()),
                    index_path,
                )));
            }
            Err(e) => return Err(read_err(e)),
        };
        let stamp = (meta.len(), meta.modified().ok());
        if let Some((cached_stamp, cached)) = lock(&self.index_cache).as_ref()
            && *cached_stamp == stamp
        {
            return Ok(cached.clone());
        }
        let file = gix::index::File::at(&index_path, gix.object_hash(), false, Default::default())
            .map_err(read_err)?;
        let arc = Arc::new(file);
        *lock(&self.index_cache) = Some((stamp, arc.clone()));
        Ok(arc)
    }

    pub fn invalidate_index_cache(&self) {
        *lock(&self.index_cache) = None;
    }

    pub fn carry_over_from(&self, old: &Repo) {
        self.caches.carry_over_from(&old.caches);
    }

    /// A hash of every ref but gitgud's own and where it points, HEAD, and the config file's
    /// size and time: what results built from the refs (stacks, unpushed paths) depend on.
    pub fn refs_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let gix = self.gix();
        let mut h = std::collections::hash_map::DefaultHasher::new();
        hash_ref_tips(&gix, &mut h);
        gix.head_name()
            .ok()
            .flatten()
            .map(|n| n.to_string())
            .hash(&mut h);
        gix.head_id().ok().map(|id| id.detach()).hash(&mut h);
        if let Ok(meta) = std::fs::metadata(gix.common_dir().join("config")) {
            meta.len().hash(&mut h);
            meta.modified().ok().hash(&mut h);
        }
        h.finish()
    }

    /// The contents of blob `id`.
    pub fn blob(&self, id: gix::ObjectId) -> Result<Vec<u8>, Error> {
        let repo = self.gix();
        let mut blob = repo.find_blob(id).map_err(read_err)?;
        Ok(std::mem::take(&mut blob.data))
    }

    /// The branch and file changes, like `git status --untracked-files=all --no-renames`.
    ///
    /// # Errors
    /// [`Error::Read`] when gix can't read HEAD, the index or the work tree.
    pub fn status(&self) -> Result<Status, Error> {
        Ok(self.status_with_stale_check()?.0)
    }

    pub fn status_with_stale_check(&self) -> Result<(Status, bool), Error> {
        let (entries, has_stale_stats) = self.entries_in_checked(Vec::new())?;
        Ok((
            Status {
                root: self.root().to_owned(),
                head: self.head()?,
                entries,
            },
            has_stale_stats,
        ))
    }

    /// What HEAD points at.
    ///
    /// # Errors
    /// [`Error::Read`] when HEAD can't be read.
    pub fn head(&self) -> Result<Head, Error> {
        let repo = self.gix();
        let head = repo.head().map_err(read_err)?;
        Ok(match head.detach_repo() {
            gix::HeadOwned::Symbolic(r) => Head::Branch {
                name: r.name.shorten().to_string(),
            },
            gix::HeadOwned::Unborn(name) => Head::Unborn {
                name: name.shorten().to_string(),
            },
            gix::HeadOwned::Detached { target, .. } => Head::Detached {
                id: target.to_hex_with_len(7).to_string(),
            },
        })
    }

    /// As [`Repo::status`], for `paths` only (literal paths, not patterns): a
    /// status of the whole work tree is the slow part of a click on one file.
    ///
    /// # Errors
    /// As [`Repo::status`].
    pub fn status_of(&self, paths: &[String]) -> Result<Status, Error> {
        Ok(Status {
            root: self.root().to_owned(),
            head: self.head()?,
            entries: self.status_entries_of_checked(paths)?.0,
        })
    }

    /// As [`Repo::status_of`], but the whole status when `paths` are many: gix matches each of
    /// them against every index entry.
    ///
    /// # Errors
    /// As [`Repo::status`].
    pub fn status_covering(&self, paths: &[String]) -> Result<Status, Error> {
        if paths.len() > MAX_SPECS {
            self.status()
        } else {
            self.status_of(paths)
        }
    }

    pub fn status_entries_of_checked(&self, paths: &[String]) -> Result<(Vec<Entry>, bool), Error> {
        let specs = paths
            .iter()
            .map(|p| gix::bstr::BString::from(format!(":(literal){p}")))
            .collect();
        self.entries_in_checked(specs)
    }

    /// The paths whose index entry isn't the one `before` had, stat data aside, and the
    /// submodules, whose own commits no file event tells. `None` when a path isn't UTF-8.
    ///
    /// # Errors
    /// [`Error::Read`] when the index can't be read.
    pub fn restaged_since(&self, before: &gix::index::File) -> Result<Option<Vec<String>>, Error> {
        let now = self.cached_index()?;
        let submodules = now
            .entries()
            .iter()
            .filter(|e| e.mode == gix::index::entry::Mode::COMMIT)
            .map(|e| e.path(&now));
        Ok(crate::index_diff::restaged_paths(before, &now)
            .into_iter()
            .chain(submodules)
            .map(|p| str::from_utf8(p).ok().map(str::to_owned))
            .collect())
    }

    /// Compares the index with HEAD again in `entries`, a status read before HEAD moved. What
    /// the work tree has against the index is kept as it is.
    ///
    /// # Errors
    /// [`Error::Read`] when HEAD or the index can't be read.
    pub fn restage_entries(&self, entries: &mut Vec<Entry>) -> Result<(), Error> {
        let gix = self.gix();
        let index = self.cached_index()?;
        let mut by_path: BTreeMap<String, Entry> = std::mem::take(entries)
            .into_iter()
            .map(|e| (e.path.clone(), Entry { index: None, ..e }))
            .collect();
        let tree = gix.head_tree_id_or_empty().map_err(read_err)?;
        // Without one, gix looks only under the folder gitgud was started from.
        let mut everything = gix
            .pathspec(
                false,
                None::<&str>,
                false,
                &index,
                gix::worktree::stack::state::attributes::Source::IdMapping,
            )
            .map_err(read_err)?;
        let mut staged = Vec::new();
        gix.tree_index_status(
            &tree,
            &index,
            Some(&mut everything),
            TrackRenames::Disabled,
            |change, _, _| {
                staged.push((change.location().to_owned(), staged_change(&change)));
                Ok(std::ops::ControlFlow::Continue(()))
            },
        )
        .map_err(read_err)?;
        for (path, change) in staged {
            let e = entry(&mut by_path, path.as_ref());
            if e.kind != EntryKind::Conflicted {
                e.index = Some(change?);
            }
        }
        *entries = by_path
            .into_values()
            .filter(|e| e.kind != EntryKind::Tracked || e.index.or(e.worktree).is_some())
            .collect();
        self.mark_lfs(entries)
    }

    /// Whether anything is staged, changed or untracked; stops at the first change.
    ///
    /// # Errors
    /// As [`Repo::status`].
    pub fn is_dirty(&self) -> Result<bool, Error> {
        for item in self.status_items(Vec::new())? {
            match item.map_err(read_err)? {
                Item::TreeIndex(_) => return Ok(true),
                Item::IndexWorktree(item) if item.summary().is_some() => return Ok(true),
                Item::IndexWorktree(_) => {}
            }
        }
        Ok(false)
    }

    fn status_items(&self, specs: Vec<gix::bstr::BString>) -> Result<gix::status::Iter, Error> {
        self.gix()
            .status(gix::progress::Discard)
            .map_err(read_err)?
            .untracked_files(UntrackedFiles::Files)
            .index_worktree_rewrites(None)
            .tree_index_track_renames(TrackRenames::Disabled)
            .into_iter(specs)
            .map_err(read_err)
    }

    fn entries_in_checked(
        &self,
        specs: Vec<gix::bstr::BString>,
    ) -> Result<(Vec<Entry>, bool), Error> {
        let mut iter = self.status_items(specs)?;

        let mut by_path: BTreeMap<String, Entry> = BTreeMap::new();
        for item in &mut iter {
            match item.map_err(read_err)? {
                Item::TreeIndex(change) => {
                    entry(&mut by_path, change.location()).index = Some(staged_change(&change)?);
                }
                Item::IndexWorktree(item) => {
                    let Some(summary) = item.summary() else {
                        continue;
                    };
                    let e = entry(&mut by_path, item.rela_path());
                    match summary {
                        Summary::Added
                            if matches!(item, WorktreeItem::DirectoryContents { .. }) =>
                        {
                            e.kind = EntryKind::Untracked;
                        }
                        Summary::Conflict => e.kind = EntryKind::Conflicted,
                        Summary::Removed => e.worktree = Some(Change::Deleted),
                        Summary::Modified => e.worktree = Some(Change::Modified),
                        Summary::TypeChange => e.worktree = Some(Change::TypeChange),
                        Summary::IntentToAdd | Summary::Added => e.worktree = Some(Change::Added),
                        Summary::Renamed | Summary::Copied => {
                            return Err(Error::Read(
                                "rename reported with renames disabled".into(),
                            ));
                        }
                    }
                }
            }
        }
        let has_stale_stats = iter.into_outcome().is_some_and(|o| o.has_changes());

        let mut entries: Vec<Entry> = by_path
            .into_values()
            .map(|mut e| {
                if e.kind == EntryKind::Conflicted {
                    e.index = None;
                    e.worktree = None;
                }
                e
            })
            .collect();
        self.mark_lfs(&mut entries)?;
        Ok((entries, has_stale_stats))
    }

    fn mark_lfs(&self, entries: &mut [Entry]) -> Result<(), Error> {
        let paths: Vec<&str> = entries.iter().map(|e| e.path.as_str()).collect();
        let lfs = self.lfs_paths(&paths)?;
        for e in entries {
            e.lfs = lfs.contains(&e.path);
        }
        Ok(())
    }

    /// Which of `paths` git stores through LFS (`filter=lfs`), read in-process from the
    /// attributes of the work tree, then the index, as `git check-attr` would.
    ///
    /// # Errors
    /// [`Error::Read`] when the attributes or the index can't be read.
    pub(crate) fn lfs_paths<P: AsRef<str>>(
        &self,
        paths: &[P],
    ) -> Result<std::collections::HashSet<String>, Error> {
        let mut out = std::collections::HashSet::new();
        if paths.is_empty() {
            return Ok(out);
        }
        let repo = self.gix();
        let index = self.cached_index()?;
        let mut stack = repo
            .attributes_only(&index, Source::WorktreeThenIdMapping)
            .map_err(read_err)?;
        let mut found = stack.selected_attribute_matches(["filter"]);
        for path in paths {
            let path = path.as_ref();
            stack
                .at_entry(path, None)
                .map_err(read_err)?
                .matching_attributes(&mut found);
            if found
                .iter_selected()
                .any(|m| matches!(m.assignment.state, StateRef::Value(v) if v.as_bstr() == "lfs"))
            {
                out.insert(path.to_owned());
            }
        }
        Ok(out)
    }
}

fn staged_change(change: &ChangeRef<'_, '_>) -> Result<Change, Error> {
    Ok(match change {
        ChangeRef::Addition { .. } => Change::Added,
        ChangeRef::Deletion { .. } => Change::Deleted,
        ChangeRef::Modification {
            previous_entry_mode,
            entry_mode,
            ..
        } if previous_entry_mode != entry_mode
            && !(is_regular_file(*previous_entry_mode) && is_regular_file(*entry_mode)) =>
        {
            Change::TypeChange
        }
        ChangeRef::Modification { .. } => Change::Modified,
        ChangeRef::Rewrite { .. } => {
            return Err(Error::Read("rename reported with renames disabled".into()));
        }
    })
}

fn is_regular_file(mode: gix::index::entry::Mode) -> bool {
    mode == gix::index::entry::Mode::FILE || mode == gix::index::entry::Mode::FILE_EXECUTABLE
}

fn entry<'a>(by_path: &'a mut BTreeMap<String, Entry>, path: &BStr) -> &'a mut Entry {
    let path = path.to_string();
    by_path.entry(path.clone()).or_insert(Entry {
        path,
        kind: EntryKind::Tracked,
        index: None,
        worktree: None,
        lfs: false,
    })
}

pub fn read_err(err: impl std::error::Error) -> Error {
    Error::Read(err.to_string())
}

/// A folder of its own under `.git/gitgud/<kind>/` for one call's temporary
/// files, removed when dropped: reads run side by side, so fixed names would mix
/// one call's files with another's.
pub(crate) struct Scratch(PathBuf);

impl Scratch {
    pub(crate) fn new(repo: &Repo, kind: &str) -> Result<Self, Error> {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = repo
            .gix()
            .git_dir()
            .join("gitgud")
            .join(kind)
            .join(format!("{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).map_err(read_err)?;
        Ok(Self(dir))
    }

    pub(crate) fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    /// Writes `name` in the folder and returns its path as a `&str` argument.
    pub(crate) fn write(&self, name: &str, data: &[u8]) -> Result<String, Error> {
        let path = self.0.join(name);
        std::fs::write(&path, data).map_err(read_err)?;
        path.to_str()
            .map(str::to_owned)
            .ok_or_else(|| Error::Read(format!("{} isn't UTF-8", path.display())))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if let Err(e) = std::fs::remove_dir_all(&self.0) {
            eprintln!("gitgud: cannot remove {}: {e}", self.0.display());
        }
    }
}

/// A repository's branch and changed files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
pub struct Status {
    pub root: PathBuf,
    pub head: Head,
    /// Sorted by path.
    pub entries: Vec<Entry>,
}

/// What HEAD points at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Head {
    Branch {
        name: String,
    },
    /// A branch with no commits yet.
    Unborn {
        name: String,
    },
    /// A commit, by its 7-character id.
    Detached {
        id: String,
    },
}

/// One changed path, relative to the work tree root with `/` separators.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
pub struct Entry {
    pub path: String,
    pub kind: EntryKind,
    /// HEAD to index. Always `None` for untracked and conflicted entries.
    pub index: Option<Change>,
    /// Index to work tree. Always `None` for untracked and conflicted entries.
    pub worktree: Option<Change>,
    /// Stored through LFS (`filter=lfs`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub lfs: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum EntryKind {
    Tracked,
    Untracked,
    Conflicted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum Change {
    Added,
    Modified,
    Deleted,
    TypeChange,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0} is not inside a git repository")]
    NotARepo(PathBuf),
    #[error("{0} is a bare repository; gitgud needs a work tree")]
    Bare(PathBuf),
    #[error("could not read the repository: {0}")]
    Read(String),
    #[error("repository {0} is not open")]
    UnknownRepo(u32),
    #[error("{0} changed since its diff was shown; look again and retry")]
    Stale(String),
    /// gitgud won't do this, for a reason the message gives in plain words.
    #[error("{0}")]
    Refused(String),
    /// A version's LFS object isn't in the store.
    #[error("{0}")]
    NotDownloaded(String),
    #[error("{0} is not in that version")]
    NotInVersion(String),
    /// A conflicted file that can't be merged as text, with why.
    #[error("{0}: pick a side")]
    NotText(String),
    /// A commit nobody confirmed would put files back to before earlier commits.
    #[error("this commit would undo {}", undone(.0))]
    UndoesCommits(Vec<Reversion>),
    #[error("cancelled")]
    Cancelled,
    #[error(transparent)]
    Git(#[from] crate::git::Error),
    /// A git CLI call failed; `message` is git's own output.
    #[error("{message}")]
    Command { command: String, message: String },
}

fn undone(reversions: &[Reversion]) -> String {
    let commits: Vec<String> = reversions
        .iter()
        .map(|r| format!("{} \"{}\" by {}", r.short_id, r.subject, r.author))
        .collect();
    commits.join(", ")
}

/// The commits a shallow clone was cut at, sorted; none in a full clone. Git reads them as
/// root commits.
pub(crate) fn shallow_commits(repo: &gix::Repository) -> Result<Vec<gix::ObjectId>, Error> {
    let commits = repo.shallow_commits().map_err(read_err)?;
    Ok(commits.map_or_else(Vec::new, |c| c.iter().copied().collect()))
}

pub(crate) fn short_oid(oid: &str) -> String {
    oid.chars().take(7).collect()
}

/// HEAD's tree, empty before the first commit.
pub(crate) fn head_tree_or_empty(repo: &gix::Repository) -> Result<gix::Tree<'_>, Error> {
    let id = repo.head_tree_id_or_empty().map_err(read_err)?;
    repo.find_tree(id).map_err(read_err)
}

/// Hashes every ref but gitgud's own and where it points, whatever order they are listed in.
pub(crate) fn hash_ref_tips(repo: &gix::Repository, h: &mut impl std::hash::Hasher) {
    use std::hash::Hash;
    let mut tips: Vec<(String, String)> = Vec::new();
    if let Ok(refs) = repo.references()
        && let Ok(iter) = refs.all()
    {
        for r in iter.flatten() {
            let name = r.name().as_bstr().to_string();
            if !name.starts_with("refs/gitgud/") {
                tips.push((name, format!("{:?}", r.target())));
            }
        }
    }
    tips.sort();
    tips.hash(h);
}

/// `commit`'s parents as git sees them: none where a shallow clone was cut.
pub fn parents_of(
    repo: &gix::Repository,
    commit: &gix::Commit,
) -> Result<Vec<gix::ObjectId>, Error> {
    if shallow_commits(repo)?.contains(&commit.id) {
        return Ok(Vec::new());
    }
    Ok(commit.parent_ids().map(gix::Id::detach).collect())
}

pub(crate) fn rev_walk_excluding<'a>(
    repo: &'a gix::Repository,
    tip: gix::ObjectId,
    hidden: impl IntoIterator<Item = gix::ObjectId>,
) -> Result<impl Iterator<Item = Result<gix::revision::walk::Info<'a>, Error>> + 'a, Error> {
    let walk = repo
        .rev_walk([tip])
        .with_hidden(hidden)
        .all()
        .map_err(read_err)?;
    Ok(walk.map(|info| info.map_err(read_err)))
}
