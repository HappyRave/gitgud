use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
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

use crate::model::cache::InfoCache;
use crate::unity_yaml::GuidIndex;

/// An open repository with a work tree. Cheap to share across threads.
pub struct Repo {
    inner: gix::ThreadSafeRepository,
    root: PathBuf,
    lfs_objects: PathBuf,
    /// Unity asset GUIDs -> paths, built on first use; see `unity_yaml::repo_guid_index`.
    pub(crate) guid_index: Mutex<Option<Arc<GuidIndex>>>,
    /// Set when files may have changed; the index is then refreshed on next use.
    pub(crate) guid_index_stale: AtomicBool,
    /// GUIDs -> paths from the `.meta` files of recently read commit trees, newest last.
    pub(crate) tree_guids: Mutex<Vec<(gix::ObjectId, TreeGuids)>>,
    /// The GUID of each `.meta` blob read so far: most are the same in every commit.
    pub(crate) meta_blob_guids: Mutex<HashMap<gix::ObjectId, Option<String>>>,
    /// Recent 3D model infos; see `Repo::model_info`.
    pub(crate) model_infos: Mutex<InfoCache>,
    /// Paths found gitignored on disk (or not); see `Repo::ignored_on_disk`.
    pub(crate) ignored: Mutex<HashMap<String, bool>>,
    /// The scenes or prefabs last read for their inline meshes (both sides of a
    /// compare), so a scene's hundreds of meshes don't each re-read it; see
    /// `Repo::inline_mesh`.
    pub(crate) inline_sources: Mutex<Vec<(String, crate::model::InlineSlot)>>,
    /// Recent versions' file listings; see `model::tree::Files::new`.
    pub(crate) listings: Mutex<Vec<(crate::model::cache::Origin, Arc<crate::model::tree::Listed>)>>,
    /// Property merge results not saved yet, by path; see `Version::Draft`.
    pub(crate) drafts: Mutex<HashMap<String, Arc<Vec<u8>>>>,
    /// The op log's LFS objects reachability from refs, keyed by non-gitgud ref tips.
    pub(crate) oplog_only_lfs: Mutex<Option<(u64, HashMap<String, bool>)>>,
    /// Stacked branches with the [`Repo::refs_key`] they were found for.
    pub(crate) stacks: Mutex<Option<(u64, Vec<crate::stacks::BranchStack>)>>,
    /// Each commit's changed paths, for find; see `Repo::changed_paths`.
    pub(crate) changed_paths: Mutex<crate::changed_paths::ChangedPathsCache>,
    /// `git lfs ls-files`' paths, oids, and sizes with the key of HEAD and staged LFS changes;
    /// see `partial_lfs::lfs_files`.
    pub(crate) lfs_listing: Mutex<Option<(u64, LfsListing)>>,
    /// Cached unpushed commit paths keyed by branch/remote ref tips; see `partial_lfs::edited_paths`.
    pub(crate) unpushed_paths: Mutex<Option<(u64, Arc<std::collections::BTreeSet<String>>)>>,
    /// Parsed 3-way conflict stages for active property merges (LRU).
    pub(crate) merge_stages: Mutex<Vec<crate::unity_merge::CachedMergeStages>>,
    /// The last line counts of the working copy; see `change_stats`.
    pub(crate) counted: Mutex<crate::change_stats::Counted>,
    /// The overlap radar's last answer; see `overlap`.
    pub(crate) overlap: Mutex<Option<crate::overlap::Kept>>,
    /// Parsed `.git/index` keyed by `(file_len, modified)`.
    index_cache: Mutex<Option<(IndexStamp, Arc<gix::index::File>)>>,
}

type IndexStamp = (u64, Option<std::time::SystemTime>);

/// LFS file paths, oids, and sizes.
pub(crate) type LfsListing = Arc<Vec<(String, String, u64)>>;

/// GUID -> asset path, from one tree's `.meta` files.
pub(crate) type TreeGuids = Arc<HashMap<String, String>>;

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
        guid_index: Mutex::new(None),
        guid_index_stale: AtomicBool::new(false),
        tree_guids: Mutex::new(Vec::new()),
        meta_blob_guids: Mutex::new(HashMap::new()),
        model_infos: Mutex::new(InfoCache::default()),
        ignored: Mutex::new(HashMap::new()),
        inline_sources: Mutex::new(Vec::new()),
        listings: Mutex::new(Vec::new()),
        drafts: Mutex::new(HashMap::new()),
        oplog_only_lfs: Mutex::new(None),
        stacks: Mutex::new(None),
        changed_paths: Mutex::new(crate::changed_paths::ChangedPathsCache::default()),
        lfs_listing: Mutex::new(None),
        unpushed_paths: Mutex::new(None),
        merge_stages: Mutex::new(Vec::new()),
        counted: Mutex::new(crate::change_stats::Counted::default()),
        overlap: Mutex::new(None),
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

    /// The folder git-lfs keeps its objects in: `.git/lfs/objects` unless `lfs.storage` moved it.
    pub(crate) fn lfs_objects(&self) -> &Path {
        &self.lfs_objects
    }

    pub(crate) fn gix(&self) -> gix::Repository {
        self.inner.to_thread_local()
    }

    pub(crate) fn cached_index(&self) -> Result<Arc<gix::index::File>, Error> {
        let gix = self.gix();
        let index_path = gix.index_path();
        let meta = match std::fs::metadata(&index_path) {
            Ok(meta) => meta,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                *self
                    .index_cache
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
                return Ok(Arc::new(gix::index::File::from_state(
                    gix::index::State::new(gix.object_hash()),
                    index_path,
                )));
            }
            Err(e) => return Err(read_err(e)),
        };
        let stamp = (meta.len(), meta.modified().ok());
        if let Some((cached_stamp, cached)) = self
            .index_cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            && *cached_stamp == stamp
        {
            return Ok(cached.clone());
        }
        let file = gix::index::File::at(&index_path, gix.object_hash(), false, Default::default())
            .map_err(read_err)?;
        let arc = Arc::new(file);
        *self
            .index_cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some((stamp, arc.clone()));
        Ok(arc)
    }

    pub(crate) fn invalidate_index_cache(&self) {
        *self
            .index_cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    }

    pub(crate) fn carry_over_from(&self, old: &Repo) {
        let drafts = old
            .drafts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        *self
            .drafts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = drafts;
        let meta_blob_guids = old
            .meta_blob_guids
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        *self
            .meta_blob_guids
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = meta_blob_guids;
        let tree_guids = old
            .tree_guids
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        *self
            .tree_guids
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = tree_guids;
        let changed_paths = old
            .changed_paths
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        *self
            .changed_paths
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = changed_paths;
    }

    /// A hash of every ref and where it points, HEAD, and the config file's size and
    /// time: what results built from the refs (stacks, reachability) depend on.
    pub(crate) fn refs_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let gix = self.gix();
        let mut h = std::collections::hash_map::DefaultHasher::new();
        let mut tips: Vec<(String, String)> = Vec::new();
        if let Ok(refs) = gix.references()
            && let Ok(iter) = refs.all()
        {
            for r in iter.flatten() {
                tips.push((r.name().as_bstr().to_string(), format!("{:?}", r.target())));
            }
        }
        tips.sort();
        tips.hash(&mut h);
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

    /// The commit id `rev` (a branch, tag, id, `stash@{0}`...) names.
    ///
    /// # Errors
    /// [`Error::Refused`] when it names no commit here, or starts with `-` (git
    /// would read it as an option).
    pub(crate) fn resolve_commit(
        &self,
        git: &crate::cli::GitCli,
        rev: &str,
    ) -> Result<String, Error> {
        let rev = rev.trim();
        if rev.is_empty() || rev.starts_with('-') {
            return Err(Error::Refused(format!("{rev:?} isn't a commit")));
        }
        let spec = format!("{rev}^{{commit}}");
        let (code, out, _) = git.run_status(
            self.root(),
            &["rev-parse", "--verify", "-q", "--end-of-options", &spec],
            None,
        )?;
        if code != 0 {
            return Err(Error::Refused(format!(
                "{rev} isn't a branch, tag or commit here"
            )));
        }
        Ok(out.trim().to_owned())
    }

    /// `git check-attr` of each of `names` for each of `paths`, as
    /// (path, attribute, value) with value `unspecified`, `set`, `unset` or the text.
    ///
    /// # Errors
    /// Git's error.
    pub(crate) fn attributes<P: AsRef<str>>(
        &self,
        git: &crate::cli::GitCli,
        paths: &[P],
        names: &[&str],
    ) -> Result<Vec<(String, String, String)>, Error> {
        if paths.is_empty() {
            return Ok(Vec::new());
        }
        let mut input = Vec::new();
        for p in paths {
            input.extend_from_slice(p.as_ref().as_bytes());
            input.push(0);
        }
        let mut args = vec!["check-attr", "-z", "--stdin"];
        args.extend_from_slice(names);
        let out = git.run(self.root(), &args, Some(&input))?;
        let fields: Vec<&str> = out.split('\0').collect();
        Ok(fields
            .as_chunks::<3>()
            .0
            .iter()
            .map(|[path, attr, value]| {
                ((*path).to_owned(), (*attr).to_owned(), (*value).to_owned())
            })
            .collect())
    }

    /// Which of `paths` git stores through LFS (`filter=lfs`).
    ///
    /// # Errors
    /// Git's error.
    pub(crate) fn lfs_paths<P: AsRef<str>>(
        &self,
        git: &crate::cli::GitCli,
        paths: &[P],
    ) -> Result<std::collections::HashSet<String>, Error> {
        Ok(self
            .attributes(git, paths, &["filter"])?
            .into_iter()
            .filter(|(_, _, value)| value == "lfs")
            .map(|(path, _, _)| path)
            .collect())
    }

    /// The contents of blob `id`.
    pub(crate) fn blob(&self, id: gix::ObjectId) -> Result<Vec<u8>, Error> {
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

    pub(crate) fn status_with_stale_check(&self) -> Result<(Status, bool), Error> {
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

    fn head(&self) -> Result<Head, Error> {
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

    pub(crate) fn status_entries_of_checked(
        &self,
        paths: &[String],
    ) -> Result<(Vec<Entry>, bool), Error> {
        let specs = paths
            .iter()
            .map(|p| gix::bstr::BString::from(format!(":(literal){p}")))
            .collect();
        self.entries_in_checked(specs)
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
                    let kind = match &change {
                        ChangeRef::Addition { .. } => Change::Added,
                        ChangeRef::Deletion { .. } => Change::Deleted,
                        ChangeRef::Modification {
                            previous_entry_mode,
                            entry_mode,
                            ..
                        } if previous_entry_mode != entry_mode
                            && !(is_regular_file(*previous_entry_mode)
                                && is_regular_file(*entry_mode)) =>
                        {
                            Change::TypeChange
                        }
                        ChangeRef::Modification { .. } => Change::Modified,
                        ChangeRef::Rewrite { .. } => {
                            return Err(Error::Read(
                                "rename reported with renames disabled".into(),
                            ));
                        }
                    };
                    entry(&mut by_path, change.location()).index = Some(kind);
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
        if entries.is_empty() {
            return Ok(());
        }
        let repo = self.gix();
        let index = repo.index_or_empty().map_err(read_err)?;
        let mut stack = repo
            .attributes_only(&index, Source::WorktreeThenIdMapping)
            .map_err(read_err)?;
        let mut found = stack.selected_attribute_matches(["filter"]);
        for e in entries {
            stack
                .at_entry(e.path.as_str(), None)
                .map_err(read_err)?
                .matching_attributes(&mut found);
            e.lfs = found
                .iter_selected()
                .any(|m| matches!(m.assignment.state, StateRef::Value(v) if v.as_bstr() == "lfs"));
        }
        Ok(())
    }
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

pub(crate) fn read_err(err: impl std::error::Error) -> Error {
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Status {
    pub root: PathBuf,
    pub head: Head,
    /// Sorted by path.
    pub entries: Vec<Entry>,
}

/// What HEAD points at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum EntryKind {
    Tracked,
    Untracked,
    Conflicted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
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
    #[error("cancelled")]
    Cancelled,
    #[error(transparent)]
    Git(#[from] crate::git::Error),
    /// A git CLI call failed; `message` is git's own output.
    #[error("{message}")]
    Command { command: String, message: String },
}

/// The commits a shallow clone was cut at, sorted; none in a full clone. Git reads them as
/// root commits.
pub(crate) fn shallow_commits(repo: &gix::Repository) -> Result<Vec<gix::ObjectId>, Error> {
    let commits = repo.shallow_commits().map_err(read_err)?;
    Ok(commits.map_or_else(Vec::new, |c| c.iter().copied().collect()))
}

/// `commit`'s parents as git sees them: none where a shallow clone was cut.
pub(crate) fn parents_of(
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
