use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use crate::repo::{Entry, EntryKind, Error, Repo, Status, read_err};
use crate::sync::lock;
use crate::unity_scan::{find_unity_root, project_prefix, read_meta_guid};

const INDEX_HEADER: &str = "gitgud guid index 1";

/// Classification of a `.meta` consistency warning.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum MetaIssueKind {
    MissingMeta,
    OrphanMeta,
    GuidCollision,
    CaseMismatch,
}

/// Non-blocking warning about `.meta` files paired with assets in Working Copy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct MetaIssue {
    pub kind: MetaIssueKind,
    pub path: String,
    pub detail: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetaPairMode {
    Any,
    Stage,
    Unstage,
    Discard,
}

/// Maps Unity `.meta` 32-hex GUIDs to asset paths relative to the Unity project root.
#[derive(Debug, Clone, Default)]
pub struct GuidIndex {
    guid_to_path: HashMap<String, String>,
    /// Every `.meta` file read, by path: its size, modified time and GUID.
    metas: HashMap<String, MetaStamp>,
    /// How many `.meta` files the last update had to read.
    pub reread: usize,
    /// Whether it follows a link, behind which no file event tells what moved.
    linked: bool,
}

#[derive(Debug, Clone)]
struct MetaStamp {
    len: u64,
    modified: Option<SystemTime>,
    guid: Option<String>,
}

impl GuidIndex {
    /// Builds an in-memory GUID -> asset-path index by scanning `project_root/Assets`.
    #[must_use]
    pub fn build(project_root: &Path) -> Self {
        Self::update(project_root, None)
    }

    /// Rescans `project_root/Assets`, re-reading only the `.meta` files whose size or
    /// modified time differ from `previous`.
    #[must_use]
    pub fn update(project_root: &Path, previous: Option<&GuidIndex>) -> Self {
        let mut metas = HashMap::new();
        let mut reread = 0;
        let linked = AtomicBool::new(false);
        for folder in ["Assets", "Packages"] {
            let dir = project_root.join(folder);
            if dir.is_dir() {
                if fs::symlink_metadata(&dir).is_ok_and(|m| m.is_symlink()) {
                    linked.store(true, Ordering::Relaxed);
                }
                let mut ancestors = Vec::new();
                if let Ok(c) = fs::canonicalize(&dir) {
                    ancestors.push(c);
                }
                walk_metas(
                    project_root,
                    &dir,
                    previous.map(|p| &p.metas),
                    &ancestors,
                    &linked,
                    &mut metas,
                    &mut reread,
                );
            }
        }
        let mut raw: HashMap<&str, Vec<&str>> = HashMap::new();
        for (path, stamp) in &metas {
            if let Some(g) = &stamp.guid {
                raw.entry(g).or_default().push(path);
            }
        }
        let mut guid_to_path = HashMap::with_capacity(raw.len());
        for (guid, mut paths) in raw {
            paths.sort_unstable();
            let first = paths[0];
            let asset = first.strip_suffix(".meta").unwrap_or(first).to_owned();
            guid_to_path.insert(guid.to_owned(), asset);
        }
        Self {
            guid_to_path,
            metas,
            reread,
            linked: linked.into_inner(),
        }
    }

    /// Every `.meta` file (project-relative) by the GUID it holds; more than one is a collision.
    #[must_use]
    pub fn metas_by_guid(&self) -> HashMap<&str, Vec<&str>> {
        let mut out: HashMap<&str, Vec<&str>> = HashMap::new();
        for (path, stamp) in &self.metas {
            if let Some(g) = &stamp.guid {
                out.entry(g).or_default().push(path);
            }
        }
        out
    }

    /// How many `.meta` files the index knows.
    #[must_use]
    pub fn meta_count(&self) -> usize {
        self.metas.len()
    }

    /// Writes each `.meta` file's size, time and GUID to `file`, so the next session
    /// only re-reads the files that changed.
    pub fn save(&self, file: &Path) -> std::io::Result<()> {
        use std::fmt::Write;
        let mut out = String::with_capacity(self.metas.len() * 100);
        out.push_str(INDEX_HEADER);
        out.push('\n');
        for (path, s) in &self.metas {
            let time = s
                .modified
                .and_then(|m| m.duration_since(SystemTime::UNIX_EPOCH).ok())
                .map_or_else(|| "-".to_owned(), |d| d.as_nanos().to_string());
            let guid = s.guid.as_deref().unwrap_or("-");
            let _ = writeln!(out, "{}\t{time}\t{guid}\t{path}", s.len);
        }
        crate::atomic_file::write_atomic(file, out.as_bytes(), false)
    }

    /// The stamps [`Self::save`] wrote, to update from; `None` when there's no usable file.
    pub fn load(file: &Path) -> Option<Self> {
        let text = fs::read_to_string(file).ok()?;
        let mut lines = text.lines();
        if lines.next()? != INDEX_HEADER {
            return None;
        }
        let mut metas = HashMap::new();
        for line in lines {
            let mut f = line.splitn(4, '\t');
            let (Some(len), Some(time), Some(guid), Some(path)) =
                (f.next(), f.next(), f.next(), f.next())
            else {
                continue;
            };
            let Ok(len) = len.parse() else {
                continue;
            };
            let modified = time
                .parse::<u64>()
                .ok()
                .map(|n| SystemTime::UNIX_EPOCH + std::time::Duration::from_nanos(n));
            let guid = (guid != "-").then(|| guid.to_owned());
            metas.insert(
                path.to_owned(),
                MetaStamp {
                    len,
                    modified,
                    guid,
                },
            );
        }
        Some(Self {
            guid_to_path: HashMap::new(),
            metas,
            reread: 0,
            linked: false,
        })
    }

    /// Resolves a 32-hex Unity asset GUID (case-insensitive) to its project-relative asset path.
    #[must_use]
    pub fn resolve_guid(&self, guid: &str) -> Option<&str> {
        self.guid_to_path
            .get(&guid.to_ascii_lowercase())
            .map(String::as_str)
    }

    /// The GUID in the `.meta` file at project-relative `meta`, when the index read one there.
    #[must_use]
    pub fn guid_in(&self, meta: &str) -> Option<&str> {
        self.metas.get(meta)?.guid.as_deref()
    }

    /// Resolves a 32-hex GUID to its asset file stem or script name (e.g. `PlayerController.cs`).
    #[must_use]
    pub fn script_name(&self, guid: &str) -> Option<String> {
        let asset = self.resolve_guid(guid)?;
        let p = Path::new(asset);
        if p.extension().and_then(|e| e.to_str()) == Some("cs") {
            return p.file_name().and_then(|n| n.to_str()).map(str::to_owned);
        }
        p.file_stem().and_then(|n| n.to_str()).map(str::to_owned)
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.guid_to_path.is_empty()
    }
}

/// Collects the `.meta` files under `dir`; listing a folder gives each file's size and
/// time without opening it, so only new or changed files are read. Folders are
/// walked in parallel.
fn walk_metas(
    root: &Path,
    dir: &Path,
    previous: Option<&HashMap<String, MetaStamp>>,
    ancestors: &[PathBuf],
    linked: &AtomicBool,
    out: &mut HashMap<String, MetaStamp>,
    reread: &mut usize,
) {
    use rayon::prelude::*;
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut dirs = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') || name.ends_with('~') {
            continue;
        }
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() || (kind.is_symlink() && path.is_dir()) {
            // Only a link needs the disk to tell where it leads.
            let real = if kind.is_symlink() {
                linked.store(true, Ordering::Relaxed);
                fs::canonicalize(&path).ok()
            } else {
                ancestors.last().map(|a| a.join(entry.file_name()))
            };
            if let Some(real) = real
                && !ancestors.contains(&real)
            {
                let mut next = ancestors.to_vec();
                next.push(real);
                dirs.push((path, next));
            }
            continue;
        }
        if !name.ends_with(".meta") {
            continue;
        }
        let Ok(rel) = path.strip_prefix(root) else {
            continue;
        };
        let rel = rel.to_string_lossy().replace('\\', "/");
        let (len, modified) = entry
            .metadata()
            .map_or((0, None), |m| (m.len(), m.modified().ok()));
        let guid = match previous.and_then(|p| p.get(&rel)) {
            Some(s) if s.len == len && s.modified == modified && modified.is_some() => {
                s.guid.clone()
            }
            _ => {
                *reread += 1;
                read_meta_guid(&path)
            }
        };
        out.insert(
            rel,
            MetaStamp {
                len,
                modified,
                guid,
            },
        );
    }
    let found: Vec<_> = dirs
        .par_iter()
        .map(|(d, next)| {
            let mut out = HashMap::new();
            let mut reread = 0;
            walk_metas(root, d, previous, next, linked, &mut out, &mut reread);
            (out, reread)
        })
        .collect();
    for (metas, n) in found {
        out.extend(metas);
        *reread += n;
    }
}

pub fn guid_index_file(repo: &Repo) -> PathBuf {
    repo.git_dir().join("gitgud").join("guid-index")
}

#[derive(Default)]
pub struct GuidIndexCache {
    pub index: Option<Arc<GuidIndex>>,
    pub stale: bool,
}

/// The repo's GUID index: built once (from the saved one when there is one) and
/// brought up to date after [`forget_guid_index`], saved whenever it changed.
pub fn repo_guid_index(repo: &Repo) -> Arc<GuidIndex> {
    let slot = repo.caches.get_unity::<GuidIndexCache>();
    let mut cached = lock(&slot);
    let stale = std::mem::take(&mut cached.stale);
    if let Some(index) = cached.index.as_ref()
        && !stale
    {
        return index.clone();
    }
    let Some(project) = find_unity_root(repo.root()) else {
        let empty = Arc::new(GuidIndex::default());
        cached.index = Some(empty.clone());
        return empty;
    };
    let file = guid_index_file(repo);
    let previous = cached
        .index
        .clone()
        .or_else(|| GuidIndex::load(&file).map(Arc::new));
    let index = Arc::new(GuidIndex::update(&project, previous.as_deref()));
    let changed = index.reread > 0 || previous.is_none_or(|p| p.metas.len() != index.metas.len());
    if changed && let Err(e) = index.save(&file) {
        eprintln!(
            "gitgud: cannot save the GUID index to {}: {e}",
            file.display()
        );
    }
    cached.index = Some(index.clone());
    index
}

/// Drops the GUID index from memory and disk; the next use rebuilds it from scratch.
pub fn clear_guid_index(repo: &Repo) -> Result<(), Error> {
    if let Some(slot) = repo.caches.peek::<GuidIndexCache>() {
        *lock(&slot) = GuidIndexCache::default();
    }
    match fs::remove_file(guid_index_file(repo)) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(read_err(e)),
    }
}

/// Marks the GUID index out of date, so its next use re-reads the `.meta` files that changed.
pub fn forget_guid_index(repo: &Repo) {
    if let Some(slot) = repo.caches.peek::<GuidIndexCache>() {
        lock(&slot).stale = true;
    }
}

/// As [`forget_guid_index`], for a refresh that saw no `.meta` file move: only an index that
/// follows links can be out of date then.
pub fn forget_linked_guid_index(repo: &Repo) {
    if let Some(slot) = repo.caches.peek::<GuidIndexCache>() {
        let mut cached = lock(&slot);
        cached.stale |= cached.index.as_ref().is_some_and(|i| i.linked);
    }
}

pub fn meta_twin(path: &str) -> Option<String> {
    if let Some(asset) = path.strip_suffix(".meta") {
        (!asset.is_empty() && !asset.ends_with('/')).then(|| asset.to_owned())
    } else if !path.is_empty() {
        Some(format!("{path}.meta"))
    } else {
        None
    }
}

/// Expands changed file paths with any matching `.meta` <-> asset twin eligible for `mode`.
#[must_use]
pub fn expand_meta_pairs_for(
    status: &Status,
    paths: &[String],
    mode: MetaPairMode,
) -> (Vec<String>, Vec<String>) {
    let entries: HashMap<&str, &Entry> = status
        .entries
        .iter()
        .map(|e| (e.path.as_str(), e))
        .collect();
    let mut out: Vec<String> = Vec::with_capacity(paths.len() * 2);
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut paired_notes = Vec::new();

    for p in paths {
        if seen.insert(p.clone()) {
            out.push(p.clone());
        }
        let Some(twin) = meta_twin(p) else {
            continue;
        };
        let Some(&twin_entry) = entries.get(twin.as_str()) else {
            continue;
        };
        let primary_entry = entries.get(p.as_str()).copied();
        let eligible = match mode {
            MetaPairMode::Any => true,
            MetaPairMode::Stage => {
                twin_entry.kind == EntryKind::Untracked || twin_entry.worktree.is_some()
            }
            MetaPairMode::Unstage => twin_entry.index.is_some(),
            MetaPairMode::Discard => {
                twin_entry.worktree.is_some()
                    || (primary_entry.is_some_and(|e| e.kind == EntryKind::Untracked)
                        && twin_entry.kind == EntryKind::Untracked)
            }
        };
        if eligible && seen.insert(twin.clone()) {
            paired_notes.push(twin.clone());
            out.push(twin);
        }
    }
    (out, paired_notes)
}

/// Expands changed file paths with any changed `.meta` <-> asset twin present in `status`.
#[must_use]
pub fn expand_meta_pairs(status: &Status, paths: &[String]) -> (Vec<String>, Vec<String>) {
    expand_meta_pairs_for(status, paths, MetaPairMode::Any)
}

/// Checks changed paths under `Assets/` for missing `.meta`, orphan `.meta`, GUID collisions, or case mismatches.
#[must_use]
pub fn check_meta_issues(repo: &Repo, status: &Status) -> Vec<MetaIssue> {
    let root = repo.root();
    let Some(proj_prefix) = project_prefix(root) else {
        return Vec::new();
    };
    let assets_prefix = format!("{proj_prefix}Assets/");

    let mut issues = Vec::new();
    let mut changed_meta_guids: Vec<(String, String)> = Vec::new();
    // Per folder: the lowercased names more than one file shares on disk or in the git index.
    let mut clashing_in: HashMap<PathBuf, HashSet<String>> = HashMap::new();
    let mut index_siblings: HashMap<String, HashSet<String>> = HashMap::new();
    let mut names_in: HashMap<&str, HashSet<String>> = status
        .entries
        .iter()
        .filter(|e| e.path.starts_with(&assets_prefix))
        .filter_map(|e| Some((e.path.rsplit_once('/')?.0, HashSet::new())))
        .collect();
    if !names_in.is_empty()
        && let Ok(index) = repo.cached_index()
    {
        for ie in index.entries() {
            let p = String::from_utf8_lossy(ie.path(&index));
            let Some((dir, name)) = p.rsplit_once('/') else {
                continue;
            };
            let Some(names) = names_in.get_mut(dir) else {
                continue;
            };
            let lower = name.to_ascii_lowercase();
            if !names.insert(lower.clone()) {
                index_siblings
                    .entry(dir.to_owned())
                    .or_default()
                    .insert(lower);
            }
        }
    }

    for entry in &status.entries {
        let p = &entry.path;
        if !p.starts_with(&assets_prefix) {
            continue;
        }
        let rel = p.strip_prefix(&assets_prefix).unwrap_or("");
        if rel
            .split('/')
            .any(|seg| seg.starts_with('.') || seg.ends_with('~'))
        {
            continue;
        }
        let full = root.join(p);
        if p.ends_with(".meta") {
            if full.is_file() {
                let asset_rel = p.strip_suffix(".meta").unwrap_or(p);
                if !root.join(asset_rel).exists() {
                    issues.push(MetaIssue {
                        kind: MetaIssueKind::OrphanMeta,
                        path: p.clone(),
                        detail: format!(
                            "Orphan .meta file: matching asset {asset_rel} is missing on disk"
                        ),
                    });
                }
                if let Some(guid) = read_meta_guid(&full) {
                    changed_meta_guids.push((p.clone(), guid));
                }
            }
        } else if entry.kind != EntryKind::Conflicted && full.exists() {
            let meta = root.join(format!("{p}.meta"));
            if !meta.exists() {
                issues.push(MetaIssue {
                    kind: MetaIssueKind::MissingMeta,
                    path: p.clone(),
                    detail: format!("Missing .meta file for {p}; open Unity Editor to generate it"),
                });
            }
            if let Some(parent) = full.parent()
                && let Some(fname) = full.file_name().and_then(|n| n.to_str())
            {
                let clashing = clashing_in.entry(parent.to_path_buf()).or_insert_with(|| {
                    let mut seen = HashSet::new();
                    let mut twice = HashSet::new();
                    for name in fs::read_dir(parent)
                        .ok()
                        .into_iter()
                        .flatten()
                        .flatten()
                        .filter_map(|e| e.file_name().into_string().ok())
                    {
                        let lower = name.to_ascii_lowercase();
                        if !seen.insert(lower.clone()) {
                            twice.insert(lower);
                        }
                    }
                    twice
                });
                let parent_rel = p.rsplit_once('/').map_or("", |(d, _)| d);
                let in_index_clash = index_siblings
                    .get(parent_rel)
                    .is_some_and(|s| s.contains(&fname.to_ascii_lowercase()));
                if clashing.contains(&fname.to_ascii_lowercase()) || in_index_clash {
                    issues.push(MetaIssue {
                        kind: MetaIssueKind::CaseMismatch,
                        path: p.clone(),
                        detail: format!("Case-only sibling conflict near {p}"),
                    });
                }
            }
        }
    }

    if !changed_meta_guids.is_empty() {
        // The GUID index re-reads only `.meta` files whose size or time moved.
        let index = repo_guid_index(repo);
        let guid_owners = index.metas_by_guid();
        let in_repo = |p: &str| format!("{proj_prefix}{p}");
        for (meta_path, guid) in changed_meta_guids {
            if let Some(owners) = guid_owners.get(guid.as_str()) {
                let owners: Vec<String> = owners.iter().map(|o| in_repo(o)).collect();
                let others: Vec<&str> = owners
                    .iter()
                    .map(String::as_str)
                    .filter(|o| !o.eq_ignore_ascii_case(&meta_path))
                    .collect();
                if !others.is_empty() {
                    issues.push(MetaIssue {
                        kind: MetaIssueKind::GuidCollision,
                        path: meta_path.clone(),
                        detail: format!("GUID {guid} collides with {}", others.join(", ")),
                    });
                }
            }
        }
    }

    issues
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guid_index_catches_up_with_added_changed_and_deleted_metas() {
        let repo = crate::testing::TestRepo::init();
        let meta = |guid: &str| format!("fileFormatVersion: 2\nguid: {guid}\n");
        let (a, b, c, d) = (
            "aaaa0000000000000000000000000001",
            "bbbb0000000000000000000000000002",
            "cccc0000000000000000000000000003",
            "dddd0000000000000000000000000004",
        );
        repo.write(
            "ProjectSettings/ProjectVersion.txt",
            "m_EditorVersion: 6000.0.1f1\n",
        )
        .write("Assets/a.png.meta", &meta(a))
        .write("Assets/Old/d.png.meta", &meta(d));
        let r = crate::repo::open(repo.path()).unwrap();
        let first = repo_guid_index(&r);
        assert_eq!(first.resolve_guid(a), Some("Assets/a.png"));
        assert!(Arc::ptr_eq(&first, &repo_guid_index(&r)));

        repo.write(
            "Assets/a.png.meta",
            &format!("{}TextureImporter:\n", meta(c)),
        )
        .write("Assets/New/b.png.meta", &meta(b));
        std::fs::remove_dir_all(repo.path().join("Assets/Old")).unwrap();
        forget_guid_index(&r);
        let now = repo_guid_index(&r);
        assert_eq!(now.resolve_guid(a), None);
        assert_eq!(now.resolve_guid(c), Some("Assets/a.png"));
        assert_eq!(now.resolve_guid(b), Some("Assets/New/b.png"));
        assert_eq!(now.resolve_guid(d), None);
    }

    #[test]
    fn an_index_behind_a_link_is_read_again_without_a_file_event() {
        let (repo, shared) = (
            crate::testing::TestRepo::init(),
            crate::testing::TestRepo::init(),
        );
        repo.write(
            "ProjectSettings/ProjectVersion.txt",
            "m_EditorVersion: 6000.0.1f1\n",
        )
        .write("Assets/plain.txt", "x");
        let r = crate::repo::open(repo.path()).unwrap();
        let plain = repo_guid_index(&r);
        forget_linked_guid_index(&r);
        assert!(Arc::ptr_eq(&plain, &repo_guid_index(&r)), "no link");

        crate::testing::link_dir(&repo.path().join("Assets/Shared"), shared.path());
        forget_guid_index(&r);
        repo_guid_index(&r);
        let a = "aaaa0000000000000000000000000001";
        shared.write("a.png.meta", &format!("guid: {a}\n"));
        forget_linked_guid_index(&r);
        let now = repo_guid_index(&r);
        assert_eq!(now.resolve_guid(a), Some("Assets/Shared/a.png"));
    }

    #[test]
    fn saves_the_guid_index_for_the_next_session() {
        let repo = crate::testing::TestRepo::init();
        let a = "aaaa0000000000000000000000000001";
        repo.write(
            "ProjectSettings/ProjectVersion.txt",
            "m_EditorVersion: 6000.0.1f1\n",
        )
        .write(
            "Assets/a b.png.meta",
            &format!("fileFormatVersion: 2\nguid: {a}\n"),
        )
        .write("Assets/plain.txt", "x");
        let first = crate::repo::open(repo.path()).unwrap();
        assert_eq!(repo_guid_index(&first).reread, 1);
        let file = guid_index_file(&first);
        assert!(file.is_file());

        let next = crate::repo::open(repo.path()).unwrap();
        let index = repo_guid_index(&next);
        assert_eq!(index.reread, 0, "every stamp matched the saved one");
        assert_eq!(index.resolve_guid(a), Some("Assets/a b.png"));
        assert_eq!(index.meta_count(), 1);

        clear_guid_index(&next).unwrap();
        assert!(!file.exists());
        assert_eq!(repo_guid_index(&next).reread, 1);
    }

    #[test]
    fn a_link_back_to_a_folder_above_it_is_not_walked() {
        let repo = crate::testing::TestRepo::init();
        repo.write("Assets/Art/Deep/a.png.meta", "guid: aaaa\n");
        crate::testing::link_dir(
            &repo.path().join("Assets/Art/Deep/loop"),
            &repo.path().join("Assets/Art"),
        );
        assert_eq!(GuidIndex::build(repo.path()).meta_count(), 1);
    }
}
