use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use gix::bstr::BStr;
use serde::Deserialize;

use crate::cli::GitCli;
use crate::diff::blob_at;
use crate::lfs::{lfs_fetch_object, lfs_is_hydrated, lfs_object_path, parse_lfs_pointer};
use crate::paths::is_git_dir;
use crate::repo::{Error, IgnoredCache, Repo, parents_of, read_err};
use crate::sync::lock;

/// Which version of a file to read, as the image diff names it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum Version {
    /// In commit `0`.
    Commit(String),
    /// In the first parent of commit `0`.
    Parent(String),
    Head,
    Index,
    /// The file on disk, as is.
    Worktree,
    /// Stage 2 of a conflicted path; the index for any other.
    Yours,
    /// Stage 3 of a conflicted path; the index for any other.
    Theirs,
    /// A property merge's result before it's saved, the rest from the index.
    Draft,
}

#[derive(Default, Clone)]
struct DraftsCache(HashMap<String, Arc<Vec<u8>>>);

impl Repo {
    /// `path`'s unsaved property merge result, when one was drafted.
    pub fn draft(&self, path: &str) -> Option<Arc<Vec<u8>>> {
        let drafts = self.caches.get_carry::<DraftsCache>(false);
        lock(&drafts).0.get(path).cloned()
    }

    pub fn clear_drafts(&self) {
        if let Some(drafts) = self.caches.peek::<DraftsCache>() {
            lock(&drafts).0.clear();
        }
    }

    /// Replaces or drops `path`'s raw draft bytes without touching downstream preview caches.
    pub fn set_draft_raw(&self, path: &str, bytes: Option<Vec<u8>>) {
        let drafts_slot = self.caches.get_carry::<DraftsCache>(false);
        let mut drafts = lock(&drafts_slot);
        match bytes {
            Some(b) => drafts.0.insert(path.to_owned(), Arc::new(b)),
            None => drafts.0.remove(path),
        };
    }

    /// The index's LFS pointer for `path` when the work-tree file is unchanged since it
    /// was staged (git's stat check, racy entries excluded), so the working copy's
    /// texture is kept under the same key as HEAD's.
    pub fn unchanged_lfs_pointer(&self, path: &str) -> Option<Vec<u8>> {
        let index = self.cached_index().ok()?;
        let entry = index.entry_by_path(BStr::new(path))?;
        let options = gix::index::entry::stat::Options::default();
        if entry.stat.is_racy(index.timestamp(), options) {
            return None;
        }
        let meta = gix::index::fs::Metadata::from_path_no_follow(&self.root().join(path)).ok()?;
        let on_disk = gix::index::entry::Stat::from_fs(&meta).ok()?;
        if !entry.stat.matches(&on_disk, options) {
            return None;
        }
        let gix = self.gix();
        let mut blob = gix.find_blob(entry.id).ok()?;
        let (_, size) = parse_lfs_pointer(&blob.data)?;
        (size == meta.len()).then(|| blob.take_data())
    }

    /// The raw bytes of any file `path` at `version` (LFS pointers are not resolved).
    /// A gitignored file has no versions, so every version reads its disk copy.
    ///
    /// # Errors
    /// [`Error::Refused`] when `path` escapes the repo or is inside `.git`,
    /// [`Error::NotInVersion`], or [`Error::Read`].
    pub fn file_at(&self, path: &str, version: &Version) -> Result<Vec<u8>, Error> {
        let inside = !path.is_empty()
            && Path::new(path).components().all(|c| match c {
                std::path::Component::Normal(name) => !is_git_dir(name),
                _ => false,
            });
        if !inside {
            return Err(Error::Refused(format!(
                "{path} is not a path inside the repo"
            )));
        }
        match self.versioned_file(path, version) {
            Err(missing @ Error::NotInVersion(_)) if self.ignored_on_disk(path) => {
                let disk_path = crate::paths::inside(self.root(), Some(path))?;
                std::fs::read(disk_path).map_err(|_| missing)
            }
            found => found,
        }
    }

    /// Whether `path` is a gitignored file present on disk (an asset pack kept out of
    /// git): such a file is read from disk in every version. Kept until the next refresh.
    pub fn ignored_on_disk(&self, path: &str) -> bool {
        let ancestors = || {
            path.match_indices('/')
                .map(|(i, _)| format!("{}/", &path[..i]))
        };
        let ignored_cache = self.caches.get::<IgnoredCache>();
        {
            let known = lock(&ignored_cache);
            if let Some(&k) = known.0.get(path) {
                return k;
            }
            if ancestors().any(|dir| known.0.get(&dir) == Some(&true)) {
                let tracked = self
                    .cached_index()
                    .ok()
                    .is_some_and(|ix| ix.entry_by_path(BStr::new(path)).is_some());
                return !tracked && self.root().join(path).is_file();
            }
        }
        let mut ignored_dir = None;
        let ignored = self.root().join(path).is_file() && {
            let gix = self.gix();
            self.cached_index().ok().is_some_and(|index| {
                if index.entry_by_path(BStr::new(path)).is_some() {
                    return false;
                }
                let Ok(mut ex) = gix.excludes(&index, None, Default::default()) else {
                    return false;
                };
                let mut excluded = |p: &str, mode| {
                    ex.at_path(Path::new(p), Some(mode))
                        .is_ok_and(|e| e.is_excluded())
                };
                if !excluded(path, gix::index::entry::Mode::FILE) {
                    return false;
                }
                if !has_negation_ignores(self.root(), gix.common_dir(), ancestors()) {
                    // Remember the outermost ignored folder, so its other files skip this check.
                    ignored_dir = ancestors().find(|dir| {
                        excluded(dir.trim_end_matches('/'), gix::index::entry::Mode::DIR)
                    });
                }
                true
            })
        };
        let mut known = lock(&ignored_cache);
        known.0.insert(path.to_owned(), ignored);
        if let Some(dir) = ignored_dir {
            known.0.insert(dir, true);
        }
        ignored
    }

    fn versioned_file(&self, path: &str, version: &Version) -> Result<Vec<u8>, Error> {
        let missing = || Error::NotInVersion(path.to_owned());
        match version {
            Version::Worktree => {
                let disk_path = crate::paths::inside(self.root(), Some(path))?;
                match std::fs::read(disk_path) {
                    Ok(d) => Ok(d),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(missing()),
                    Err(e) => Err(read_err(e)),
                }
            }
            Version::Commit(id) | Version::Parent(id) => {
                let repo = self.gix();
                let oid = gix::ObjectId::from_hex(id.as_bytes())
                    .map_err(|_| Error::Read(format!("{id:?} is not a commit id")))?;
                let mut commit = repo.find_commit(oid).map_err(read_err)?;
                if matches!(version, Version::Parent(_)) {
                    let parents = parents_of(&repo, &commit)?;
                    let Some(parent) = parents.first() else {
                        return Err(missing());
                    };
                    commit = repo.find_commit(*parent).map_err(read_err)?;
                }
                blob_at(&repo, &commit, path)?.ok_or_else(missing)
            }
            Version::Head => {
                let repo = self.gix();
                match repo.head_commit() {
                    Ok(commit) => blob_at(&repo, &commit, path)?.ok_or_else(missing),
                    Err(_) if repo.head().map_err(read_err)?.is_unborn() => Err(missing()),
                    Err(e) => Err(read_err(e)),
                }
            }
            Version::Index => {
                let index = self.cached_index()?;
                match index.entry_by_path(BStr::new(path)) {
                    Some(e) => Ok(self.gix().find_blob(e.id).map_err(read_err)?.take_data()),
                    None => Err(missing()),
                }
            }
            Version::Yours | Version::Theirs => {
                let [_, yours, theirs] = match self.stages(path) {
                    // It isn't conflicted: both sides have what the merge made of it.
                    Err(Error::Refused(_)) => return self.versioned_file(path, &Version::Index),
                    stages => stages?,
                };
                let picked = if matches!(version, Version::Yours) {
                    yours
                } else {
                    theirs
                };
                picked.ok_or_else(missing)
            }
            Version::Draft => match self.draft(path) {
                Some(bytes) => Ok((*bytes).clone()),
                None => self.versioned_file(path, &Version::Index),
            },
        }
    }

    pub fn lfs_resolve_with_fetch(
        &self,
        git: Option<&GitCli>,
        path: &str,
        data: Vec<u8>,
        auto_fetch_max_bytes: u64,
    ) -> Result<Vec<u8>, Error> {
        if !crate::lfs::has_lfs_header(&data) {
            return Ok(data);
        }
        let (oid, size) = parse_lfs_pointer(&data)
            .ok_or_else(|| Error::Read(format!("{path} has a malformed LFS pointer")))?;
        if !lfs_is_hydrated(self, &oid) {
            if auto_fetch_max_bytes > 0 && size > auto_fetch_max_bytes {
                return Err(Error::NotDownloaded(format!(
                    "{path}: LFS object ({}) isn't downloaded — click Fetch to download",
                    format_bytes(size)
                )));
            }
            if auto_fetch_max_bytes > 0
                && let Some(git) = git
                && self.primary_remote_url().is_some()
            {
                lfs_fetch_object(git, self, &oid, size, Some(path))?;
            }
        }
        let object = lfs_object_path(self, &oid);
        match std::fs::read(&object) {
            Ok(d) => Ok(d),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(Error::NotDownloaded(
                format!("{path}: this LFS version isn't downloaded"),
            )),
            Err(e) => Err(read_err(e)),
        }
    }
}

fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let units = ["KB", "MB", "GB"];
    let mut n = bytes as f64 / 1024.0;
    let mut u = 0usize;
    while n >= 1024.0 && u < units.len() - 1 {
        n /= 1024.0;
        u += 1;
    }
    if n < 10.0 {
        format!("{n:.1} {}", units[u])
    } else {
        format!("{n:.0} {}", units[u])
    }
}

fn has_negation_ignores(
    root: &Path,
    common_dir: &Path,
    ancestors: impl Iterator<Item = String>,
) -> bool {
    let has_bang = |path: std::path::PathBuf| {
        std::fs::read_to_string(path).is_ok_and(|text| {
            text.lines()
                .any(|line| line.trim_start_matches([' ', '\t']).starts_with('!'))
        })
    };
    if has_bang(common_dir.join("info/exclude")) || has_bang(root.join(".gitignore")) {
        return true;
    }
    ancestors
        .map(|dir| root.join(dir).join(".gitignore"))
        .any(has_bang)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_side_of_a_merge_has_the_files_that_merged_cleanly() {
        let repo = crate::testing::TestRepo::init();
        repo.write("both.txt", "base\n")
            .write("gone.txt", "base\n")
            .write("same.txt", "same\n")
            .commit_all("base");
        repo.git(&["checkout", "-q", "-b", "side"]);
        repo.write("both.txt", "theirs\n")
            .write("new.txt", "new\n")
            .remove("gone.txt")
            .commit_all("theirs");
        repo.git(&["checkout", "-q", "main"]);
        repo.write("both.txt", "yours\n")
            .write("gone.txt", "yours\n")
            .commit_all("yours");
        assert!(!repo.git_ok(&["merge", "-q", "side"]), "it conflicts");
        let r = crate::repo::open(repo.path()).unwrap();
        let read = |path: &str, v: Version| match r.file_at(path, &v) {
            Ok(bytes) => Some(String::from_utf8(bytes).unwrap()),
            Err(Error::NotInVersion(_)) => None,
            Err(e) => panic!("{path}: {e}"),
        };
        for (path, yours, theirs) in [
            ("both.txt", Some("yours\n"), Some("theirs\n")),
            ("gone.txt", Some("yours\n"), None),
            ("same.txt", Some("same\n"), Some("same\n")),
            ("new.txt", Some("new\n"), Some("new\n")),
            ("none.txt", None, None),
        ] {
            assert_eq!(read(path, Version::Yours).as_deref(), yours, "{path}");
            assert_eq!(read(path, Version::Theirs).as_deref(), theirs, "{path}");
        }
    }

    #[test]
    fn file_at_rejects_empty_path_and_escaping_symlinks() {
        let repo = crate::testing::TestRepo::init();
        let outside = tempfile::tempdir().unwrap();
        let secret = outside.path().join("secret.txt");
        std::fs::write(&secret, b"top-secret").unwrap();
        let r = crate::repo::open(repo.path()).unwrap();
        assert!(matches!(
            r.file_at("", &Version::Worktree),
            Err(Error::Refused(_))
        ));

        let link = repo.path().join("escape.txt");
        #[cfg(windows)]
        let made = std::os::windows::fs::symlink_file(&secret, &link);
        #[cfg(unix)]
        let made = std::os::unix::fs::symlink(&secret, &link);
        if made.is_ok() {
            assert!(
                matches!(
                    r.file_at("escape.txt", &Version::Worktree),
                    Err(Error::Refused(_))
                ),
                "escaping worktree symlink must be refused"
            );
        }
    }
}
