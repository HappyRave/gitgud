use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use yaml_rust2::Yaml;

use super::meta::Meta;
use super::tree::{Files, base_name};
use super::yaml::scalar;
use crate::repo::{Error, Repo, TreeGuids, read_err};
use crate::sync::lock;
use crate::unity_scan::project_prefix;
use crate::unity_yaml::{GuidIndex, repo_guid_index};

#[derive(Default, Clone)]
pub struct TreeGuidsCache(pub Vec<(gix::ObjectId, TreeGuids)>);

#[derive(Default, Clone)]
pub struct MetaBlobGuidsCache(pub HashMap<gix::ObjectId, Option<String>>);

/// Resolves Unity GUIDs to repo paths for one version: the working copy's
/// index first, then the `.meta` files of that version when the GUID isn't
/// there or points at a file the version doesn't have.
pub(crate) struct Guids<'a> {
    pub files: &'a Files<'a>,
    index: Arc<GuidIndex>,
    prefix: String,
    at_version: OnceCell<TreeGuids>,
    /// Files many assets share (shader sources), read once.
    kept: RefCell<HashMap<String, Option<Rc<str>>>>,
    /// By asset path: a scene names the same few models thousands of times.
    metas: RefCell<HashMap<String, Option<Arc<Meta>>>>,
}

/// A GUID shortened for a message: `3f9a…c21`.
pub(crate) fn short(guid: &str) -> String {
    let n = guid.chars().count();
    if n <= 10 {
        return guid.to_owned();
    }
    let head: String = guid.chars().take(4).collect();
    let tail: String = guid.chars().skip(n - 3).collect();
    format!("{head}…{tail}")
}

/// How many commit trees' `.meta` scans a repo keeps.
const KEPT_TREES: usize = 8;
/// Cap on cached `.meta` blob GUID lookups per repo.
const MAX_META_BLOB_GUIDS: usize = 200_000;

impl<'a> Guids<'a> {
    pub fn new(files: &'a Files<'a>) -> Self {
        let repo = files.repo;
        Self {
            files,
            index: repo_guid_index(repo),
            prefix: project_prefix(repo.root()).unwrap_or_default(),
            at_version: OnceCell::new(),
            kept: RefCell::new(HashMap::new()),
            metas: RefCell::new(HashMap::new()),
        }
    }

    /// The `.meta` of asset `path`, read once however often it is asked for.
    pub fn meta(&self, path: &str) -> Result<Option<Arc<Meta>>, Error> {
        if let Some(meta) = self.metas.borrow().get(path) {
            return Ok(meta.clone());
        }
        let text = self.files.read_text(&format!("{path}.meta"))?;
        let meta = text.map(|t| Arc::new(Meta::parse(&t)));
        self.metas
            .borrow_mut()
            .insert(path.to_owned(), meta.clone());
        Ok(meta)
    }

    /// The text of `path`, read once however often it is asked for.
    pub fn read_kept(&self, path: &str) -> Result<Option<Rc<str>>, Error> {
        if let Some(text) = self.kept.borrow().get(path) {
            return Ok(text.clone());
        }
        let text: Option<Rc<str>> = self.files.read_text(path)?.map(Rc::from);
        self.kept.borrow_mut().insert(path.to_owned(), text.clone());
        Ok(text)
    }

    /// What a `{fileID, guid}` reference names, for a table: "none", "&<fileID>" for an
    /// object in the same file, the referenced file's name, or "missing (<guid>)".
    pub fn ref_label(&self, r: &Yaml) -> Result<String, Error> {
        let id = scalar(&r["fileID"]).unwrap_or_default();
        if id.is_empty() || id == "0" {
            return Ok("none".into());
        }
        let Some(guid) = scalar(&r["guid"]).filter(|g| !g.is_empty()) else {
            return Ok(format!("&{id}"));
        };
        Ok(self
            .path(&guid)?
            .map_or_else(|| format!("missing ({guid})"), |p| base_name(&p).to_owned()))
    }

    pub fn path(&self, guid: &str) -> Result<Option<String>, Error> {
        let guid = guid.to_ascii_lowercase();
        if let Some(p) = self.index.resolve_guid(&guid) {
            let p = format!("{}{p}", self.prefix);
            if self.files.has(&p) {
                let verify_against_meta = self.files.tree.is_some()
                    || !matches!(self.files.version, crate::image::Version::Worktree);
                if !verify_against_meta
                    || self
                        .read_kept(&format!("{p}.meta"))?
                        .as_deref()
                        .and_then(Meta::guid_only)
                        .as_deref()
                        == Some(guid.as_str())
                {
                    return Ok(Some(p));
                }
            }
        }
        if self.at_version.get().is_none() {
            let built = self.at_version_guids()?;
            let _ = self.at_version.set(built);
        }
        Ok(self.at_version.get().and_then(|m| m.get(&guid)).cloned())
    }

    /// The version's `.meta` GUIDs; a commit's are kept on the repo, since its files
    /// never change, the index's and work tree's with their listing until the next refresh.
    fn at_version_guids(&self) -> Result<TreeGuids, Error> {
        let Some(tree) = self.files.tree else {
            let live = self.files.live_guids();
            if let Some(found) = live.get() {
                return Ok(found.clone());
            }
            let built = Arc::new(self.scan_live()?);
            return Ok(live.get_or_init(|| built).clone());
        };
        let cache = self.files.repo.caches.get_carry::<TreeGuidsCache>(true);
        {
            let mut kept = lock(&cache);
            if let Some(pos) = kept.0.iter().position(|(id, _)| *id == tree) {
                let entry = kept.0.remove(pos);
                let found = entry.1.clone();
                kept.0.push(entry);
                return Ok(found);
            }
        }
        let built = Arc::new(self.scan()?);
        let mut kept = lock(&cache);
        if !kept.0.iter().any(|(id, _)| *id == tree) {
            if kept.0.len() == KEPT_TREES {
                kept.0.remove(0);
            }
            kept.0.push((tree, built.clone()));
        }
        Ok(built)
    }

    fn meta_files(&self) -> impl Iterator<Item = (usize, &str)> {
        self.files
            .paths()
            .iter()
            .enumerate()
            .filter(|(_, p)| p.ends_with(".meta"))
            .map(|(i, p)| (i, p.as_str()))
    }

    /// A commit's `.meta` GUIDs, each blob read once per repo.
    fn scan(&self) -> Result<HashMap<String, String>, Error> {
        self.scan_with_cap(MAX_META_BLOB_GUIDS)
    }

    fn scan_with_cap(&self, limit: usize) -> Result<HashMap<String, String>, Error> {
        let mut out = HashMap::new();
        let repo = self.files.repo;
        let blob_cache = repo.caches.get_carry::<MetaBlobGuidsCache>(true);
        let mut pending: Vec<(gix::ObjectId, &str)> = Vec::new();
        let mut unread: Vec<gix::ObjectId> = Vec::new();
        let mut commit_ids = std::collections::HashSet::new();
        {
            let known = lock(&blob_cache);
            let mut seen_unread = std::collections::HashSet::new();
            for (i, p) in self.meta_files() {
                let Some(id) = self.files.blob(i) else {
                    continue;
                };
                commit_ids.insert(id);
                if let Some(guid) = known.0.get(&id) {
                    if let Some(g) = guid {
                        out.entry(g.clone())
                            .or_insert_with(|| p[..p.len() - ".meta".len()].to_owned());
                    }
                } else {
                    pending.push((id, p));
                    if seen_unread.insert(id) {
                        unread.push(id);
                    }
                }
            }
        }

        if !unread.is_empty() {
            let newly_read = read_guids(repo, &unread)?;
            let read_map: HashMap<gix::ObjectId, Option<&str>> = newly_read
                .iter()
                .map(|(id, g)| (*id, g.as_deref()))
                .collect();
            for (id, p) in pending {
                if let Some(Some(g)) = read_map.get(&id) {
                    out.entry((*g).to_owned())
                        .or_insert_with(|| p[..p.len() - ".meta".len()].to_owned());
                }
            }
            let mut cache = lock(&blob_cache);
            insert_meta_blob_guids(&mut cache.0, newly_read, &commit_ids, limit);
        }
        Ok(out)
    }

    /// The index's or work tree's `.meta` GUIDs, the files read in parallel. In the work tree
    /// only those the GUID index lacks, and only up to their `guid:`.
    fn scan_live(&self) -> Result<HashMap<String, String>, Error> {
        use rayon::prelude::*;
        let paths: Vec<String> = self.meta_files().map(|(_, p)| p.to_owned()).collect();
        let guids: Vec<Option<String>> = if *self.files.version == crate::image::Version::Worktree {
            let root = self.files.repo.root();
            let (index, prefix) = (&self.index, &self.prefix);
            crate::sync::io_pool().install(|| {
                paths
                    .par_iter()
                    .map(|p| {
                        let known = p.strip_prefix(prefix).and_then(|p| index.guid_in(p));
                        known.map_or_else(
                            || read_meta_guid_head(&root.join(p)),
                            |guid| Ok(Some(guid.to_owned())),
                        )
                    })
                    .collect::<Result<_, _>>()
            })?
        } else {
            self.files.prefetch(&paths);
            paths
                .iter()
                .map(|p| Ok(self.files.read_text(p)?.and_then(|t| Meta::guid_only(&t))))
                .collect::<Result<_, Error>>()?
        };
        let mut out = HashMap::new();
        for (p, guid) in paths.iter().zip(guids) {
            if let Some(g) = guid {
                out.entry(g)
                    .or_insert_with(|| p[..p.len() - ".meta".len()].to_owned());
            }
        }
        Ok(out)
    }
}

/// `None` when the file is gone, or has no GUID near its top.
fn read_meta_guid_head(path: &Path) -> Result<Option<String>, Error> {
    let failed = |e: std::io::Error| Error::Read(format!("{}: {e}", path.display()));
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(failed(e)),
    };
    let mut reader = BufReader::new(file);
    let mut line = Vec::new();
    for _ in 0..32 {
        line.clear();
        if reader.read_until(b'\n', &mut line).map_err(failed)? == 0 {
            break;
        }
        if let Some(g) = Meta::guid_only(&String::from_utf8_lossy(&line)) {
            return Ok(Some(g));
        }
    }
    Ok(None)
}

fn insert_meta_blob_guids(
    cache: &mut HashMap<gix::ObjectId, Option<String>>,
    newly_read: Vec<(gix::ObjectId, Option<String>)>,
    keep_ids: &std::collections::HashSet<gix::ObjectId>,
    limit: usize,
) {
    cache.extend(newly_read);
    if cache.len() > limit {
        cache.retain(|id, _| keep_ids.contains(id));
    }
    if cache.len() > limit {
        let excess = cache.len() - limit;
        let drop_ids: Vec<gix::ObjectId> = cache.keys().take(excess).copied().collect();
        for id in drop_ids {
            cache.remove(&id);
        }
    }
}

/// The GUIDs of the `.meta` blobs `ids`, read in parallel (a project has thousands).
fn read_guids(
    repo: &Repo,
    ids: &[gix::ObjectId],
) -> Result<Vec<(gix::ObjectId, Option<String>)>, Error> {
    use rayon::prelude::*;
    ids.par_iter()
        .map_init(
            || repo.gix(),
            |gix, &id| {
                let blob = gix.find_blob(id).map_err(read_err)?;
                let head = &blob.data[..blob.data.len().min(1024)];
                Ok((id, Meta::guid_only(&String::from_utf8_lossy(head))))
            },
        )
        .collect()
}

impl Meta {
    /// The `guid:` line alone, without parsing the whole file.
    pub fn guid_only(text: &str) -> Option<String> {
        crate::unity::meta_guid(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::Version;
    use crate::testing::TestRepo;

    const A: &str = "aaaa1111000000000000000000000000";
    const B: &str = "bbbb2222000000000000000000000000";

    #[test]
    fn falls_back_to_the_meta_files_of_the_version() {
        let repo = TestRepo::init();
        let meta_a = format!("fileFormatVersion: 2\nguid: {}\n", A.to_ascii_uppercase());
        let meta_b = format!("guid: {B}\n");
        repo.write(
            "Game/ProjectSettings/ProjectVersion.txt",
            "m_EditorVersion: 6000.0.1f1\n",
        )
        .write("Game/Assets/Old/hull.png", "x")
        .write("Game/Assets/Old/hull.png.meta", &meta_a)
        .commit_all("one");
        let old = repo.git(&["rev-parse", "HEAD"]).trim().to_owned();
        repo.git(&["mv", "Game/Assets/Old", "Game/Assets/New"]);
        repo.write("Game/Assets/New/deck.png", "y")
            .write("Game/Assets/New/deck.png.meta", &meta_b)
            .commit_all("two");
        let r = crate::repo::open(repo.path()).unwrap();

        let now = Version::Worktree;
        let files = Files::new(&r, &now).unwrap();
        let g = Guids::new(&files);
        assert_eq!(
            g.path(A).unwrap().as_deref(),
            Some("Game/Assets/New/hull.png")
        );
        assert_eq!(
            g.path(&B.to_ascii_uppercase()).unwrap().as_deref(),
            Some("Game/Assets/New/deck.png")
        );

        let then = Version::Commit(old);
        let files = Files::new(&r, &then).unwrap();
        let g = Guids::new(&files);
        assert_eq!(
            g.path(A).unwrap().as_deref(),
            Some("Game/Assets/Old/hull.png")
        );
        assert_eq!(g.path(B).unwrap(), None);
    }

    #[test]
    fn a_work_tree_meta_that_cant_be_read_is_an_error_and_a_deleted_one_isnt() {
        let repo = TestRepo::init();
        repo.write("Assets/hull.png.meta", &format!("guid: {A}\n"))
            .write("Assets/deck.png.meta", &format!("guid: {B}\n"))
            .commit_all("one");
        let r = crate::repo::open(repo.path()).unwrap();
        let scan = || Guids::new(&Files::new(&r, &Version::Worktree).unwrap()).scan_live();

        repo.remove("Assets/hull.png.meta");
        assert_eq!(scan().unwrap().get(B).unwrap(), "Assets/deck.png");
        std::fs::create_dir(repo.path().join("Assets/hull.png.meta")).unwrap();
        let err = scan().unwrap_err().to_string();
        assert!(err.contains("hull.png.meta"), "{err}");
    }

    #[test]
    fn a_work_tree_scan_only_opens_the_metas_the_index_lacks() {
        let repo = TestRepo::init();
        repo.write(
            "Game/ProjectSettings/ProjectVersion.txt",
            "m_EditorVersion: 6000.0.1f1\n",
        )
        .write("Game/Assets/hull.png.meta", &format!("guid: {A}\n"))
        .write("Tools/deck.png.meta", &format!("guid: {B}\n"))
        .commit_all("one");
        let r = crate::repo::open(repo.path()).unwrap();
        let files = Files::new(&r, &Version::Worktree).unwrap();
        let guids = Guids::new(&files);
        // Unreadable now, which only opening it would tell.
        repo.remove("Game/Assets/hull.png.meta");
        std::fs::create_dir(repo.path().join("Game/Assets/hull.png.meta")).unwrap();

        let found = guids.scan_live().unwrap();
        assert_eq!(found.get(A).unwrap(), "Game/Assets/hull.png");
        assert_eq!(
            found.get(B).unwrap(),
            "Tools/deck.png",
            "outside the project"
        );
    }

    #[test]
    fn keeps_a_commits_meta_scan_for_the_next_lookup() {
        let repo = TestRepo::init();
        repo.write("Assets/hull.png.meta", &format!("guid: {A}\n"))
            .commit_all("one");
        let head = repo.git(&["rev-parse", "HEAD"]).trim().to_owned();
        let r = crate::repo::open(repo.path()).unwrap();
        let scans = || {
            r.caches
                .get_carry::<TreeGuidsCache>(true)
                .lock()
                .unwrap()
                .0
                .iter()
                .map(|(_, m)| m.clone())
                .collect::<Vec<_>>()
        };

        let now = Version::Worktree;
        let files = Files::new(&r, &now).unwrap();
        assert_eq!(Guids::new(&files).path(B).unwrap(), None);
        assert!(
            scans().is_empty(),
            "the working copy can change, so it isn't kept"
        );

        let at = Version::Commit(head);
        let files = Files::new(&r, &at).unwrap();
        assert_eq!(Guids::new(&files).path(B).unwrap(), None);
        let first = scans();
        assert_eq!(first.len(), 1);
        let files = Files::new(&r, &Version::Head).unwrap();
        assert_eq!(
            Guids::new(&files).path(A).unwrap().as_deref(),
            Some("Assets/hull.png")
        );
        let again = scans();
        assert_eq!(again.len(), 1);
        assert!(Arc::ptr_eq(&first[0], &again[0]));
    }

    #[test]
    fn meta_blob_guids_cache_evicts_older_entries_and_enforces_cap() {
        let id = |n: u8| gix::ObjectId::from_bytes_or_panic(&[n; 20]);
        let mut cache = HashMap::new();
        cache.insert(id(1), Some("old1".into()));
        cache.insert(id(2), Some("old2".into()));
        let keep: std::collections::HashSet<_> = [id(3), id(4)].into_iter().collect();
        insert_meta_blob_guids(
            &mut cache,
            vec![(id(3), Some("new3".into())), (id(4), Some("new4".into()))],
            &keep,
            2,
        );
        assert_eq!(cache.len(), 2);
        assert!(cache.contains_key(&id(3)) && cache.contains_key(&id(4)));

        // Even when the active commit exceeds the limit, the cap is still enforced.
        let keep_all: std::collections::HashSet<_> = [id(3), id(4), id(5)].into_iter().collect();
        insert_meta_blob_guids(&mut cache, vec![(id(5), Some("new5".into()))], &keep_all, 2);
        assert_eq!(cache.len(), 2);
    }

    #[test]
    fn scan_with_cap_returns_all_commit_guids_even_when_evicting() {
        let repo = TestRepo::init();
        let c = "cccc3333000000000000000000000000";
        repo.write("Assets/a.png.meta", &format!("guid: {A}\n"))
            .write("Assets/b.png.meta", &format!("guid: {B}\n"))
            .write("Assets/c.png.meta", &format!("guid: {c}\n"))
            .commit_all("three metas");
        let r = crate::repo::open(repo.path()).unwrap();
        let files = Files::new(&r, &Version::Head).unwrap();
        let guids = Guids::new(&files).scan_with_cap(2).unwrap();
        assert_eq!(guids.get(A).map(String::as_str), Some("Assets/a.png"));
        assert_eq!(guids.get(B).map(String::as_str), Some("Assets/b.png"));
        assert_eq!(guids.get(c).map(String::as_str), Some("Assets/c.png"));
        assert!(
            r.caches
                .get_carry::<MetaBlobGuidsCache>(true)
                .lock()
                .unwrap()
                .0
                .len()
                <= 2
        );
    }
}
