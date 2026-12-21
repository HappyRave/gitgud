use std::path::Path;

use serde::Serialize;

use crate::disk_cache::DiskCache;
use crate::model::InlineSourcesCache;
use crate::model::cache::{InfoCache, Origin};
use crate::model::guids::{MetaBlobGuidsCache, TreeGuidsCache};
use crate::model::tree::ListingsCache;
use crate::repo::{Error, IgnoredCache, Repo};
use crate::sync::lock;
use crate::unity_yaml::{GuidIndexCache, clear_guid_index, forget_guid_index, guid_index_file};

/// What gitgud keeps for a repo to go faster, for Settings › Caches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CacheStats {
    /// Where the GUID index is saved, and its size (0 until it is written).
    pub guid_index_file: String,
    pub guid_index_bytes: u64,
    /// `.meta` files the GUID index in memory knows.
    pub meta_files: usize,
    /// Commits whose `.meta` files were scanned, and `.meta` blobs read.
    pub commit_scans: usize,
    pub meta_blobs: usize,
    /// 3D model infos kept in memory.
    pub model_infos: usize,
    /// The commit-graph file (or chain folder) and its size; `None` when there is none.
    pub commit_graph_path: String,
    pub commit_graph_bytes: Option<u64>,
    /// Where Git LFS keeps downloaded objects (sizes come from `lfs_cache_stats`).
    pub lfs_objects_path: String,
    /// The 3D preview cache on disk: scene and prefab infos at commits, shrunk textures,
    /// and model files' parsed meshes (counted in `preview_bytes`).
    pub preview_cache_path: String,
    pub preview_models: usize,
    pub preview_textures: usize,
    pub preview_geometry: usize,
    pub preview_bytes: u64,
}

/// What [`Repo::clear_caches`] would free in one repo, for the strip's cache stat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RepoCache {
    pub root: String,
    /// The 3D preview cache on disk.
    pub preview_bytes: u64,
    pub preview_models: usize,
    pub preview_textures: usize,
    pub preview_geometry: usize,
    /// The saved GUID index.
    pub unity_bytes: u64,
    pub meta_files: usize,
}

fn file_bytes(path: &Path) -> Option<u64> {
    std::fs::metadata(path).ok().map(|m| m.len())
}

impl Repo {
    /// Sizes of the caches kept for this repo; builds nothing.
    #[must_use]
    pub fn cache_stats(&self) -> CacheStats {
        let index_file = guid_index_file(self);
        let common = self.gix().common_dir().to_owned();
        let info = common.join("objects").join("info");
        let single = info.join("commit-graph");
        let chain = info.join("commit-graphs");
        let (graph_path, graph_bytes) = if single.is_file() {
            let bytes = file_bytes(&single);
            (single, bytes)
        } else if chain.is_dir() {
            let bytes = std::fs::read_dir(&chain).ok().map(|entries| {
                entries
                    .flatten()
                    .filter_map(|e| e.metadata().ok())
                    .map(|m| m.len())
                    .sum()
            });
            (chain, bytes)
        } else {
            (single, None)
        };
        let preview = DiskCache::new(self);
        let preview_stats = preview.stats();
        CacheStats {
            preview_cache_path: preview.root().to_string_lossy().into_owned(),
            preview_models: preview_stats.models,
            preview_textures: preview_stats.textures,
            preview_geometry: preview_stats.geometry,
            preview_bytes: preview_stats.bytes,
            guid_index_bytes: file_bytes(&index_file).unwrap_or(0),
            guid_index_file: index_file.to_string_lossy().into_owned(),
            meta_files: self
                .caches
                .peek::<GuidIndexCache>()
                .and_then(|c| lock(&c).index.as_ref().map(|i| i.meta_count()))
                .unwrap_or(0),
            commit_scans: self
                .caches
                .peek::<TreeGuidsCache>()
                .map_or(0, |c| lock(&c).0.len()),
            meta_blobs: self
                .caches
                .peek::<MetaBlobGuidsCache>()
                .map_or(0, |c| lock(&c).0.len()),
            model_infos: self
                .caches
                .peek::<InfoCache>()
                .map_or(0, |c| lock(&c).len()),
            commit_graph_path: graph_path.to_string_lossy().into_owned(),
            commit_graph_bytes: graph_bytes,
            lfs_objects_path: self.lfs_objects().to_string_lossy().into_owned(),
        }
    }

    /// Drops the Unity reference caches: the GUID index (in memory and on disk),
    /// the commit `.meta` scans and the 3D model infos. They rebuild on next use.
    ///
    /// # Errors
    /// [`Error::Read`] when the saved GUID index can't be deleted.
    pub fn clear_unity_caches(&self) -> Result<(), Error> {
        self.caches.clear_unity();
        clear_guid_index(self)
    }

    /// The caches [`Repo::clear_caches`] drops, sized.
    #[must_use]
    pub fn repo_cache(&self) -> RepoCache {
        let stats = self.cache_stats();
        RepoCache {
            root: self.root().to_string_lossy().into_owned(),
            preview_bytes: stats.preview_bytes,
            preview_models: stats.preview_models,
            preview_textures: stats.preview_textures,
            preview_geometry: stats.preview_geometry,
            unity_bytes: stats.guid_index_bytes,
            meta_files: stats.meta_files,
        }
    }

    /// Drops every cache gitgud keeps for this repo: the 3D previews and the Unity
    /// references. Never git's own data (LFS objects, the commit-graph).
    ///
    /// # Errors
    /// As [`Repo::clear_preview_cache`] and [`Repo::clear_unity_caches`].
    pub fn clear_caches(&self) -> Result<(), Error> {
        self.invalidate_index_cache();
        self.caches.clear_all();
        self.clear_preview_cache()?;
        clear_guid_index(self)
    }

    /// Drops the 3D preview cache on disk, and what memory holds of it.
    ///
    /// # Errors
    /// [`Error::Read`] when the cache folder can't be deleted.
    pub fn clear_preview_cache(&self) -> Result<(), Error> {
        if let Some(infos) = self.caches.peek::<InfoCache>() {
            lock(&infos).clear();
        }
        crate::image::forget_shrunk_for(self);
        DiskCache::new(self)
            .clear()
            .map_err(|e| Error::Read(format!("cannot clear the preview cache: {e}")))
    }
}

/// Invalidates live work-tree caches after edits or refreshes (GUID index, live model
/// infos, ignored files, inline sources, and non-commit tree listings).
pub(crate) fn invalidate_worktree_caches(repo: &Repo) {
    forget_guid_index(repo);
    if let Some(infos) = repo.caches.peek::<InfoCache>() {
        lock(&infos).forget_live();
    }
    if let Some(ignored) = repo.caches.peek::<IgnoredCache>() {
        lock(&ignored).0.clear();
    }
    if let Some(inline) = repo.caches.peek::<InlineSourcesCache>() {
        lock(&inline).0.clear();
    }
    if let Some(listings) = repo.caches.peek::<ListingsCache>() {
        lock(&listings)
            .0
            .retain(|(origin, _)| matches!(origin, Origin::Tree(_)));
    }
}

#[cfg(test)]
mod tests {
    use crate::image::Version;
    use crate::testing::TestRepo;

    #[test]
    fn reports_and_clears_the_unity_caches() {
        let repo = TestRepo::init();
        repo.write(
            "ProjectSettings/ProjectVersion.txt",
            "m_EditorVersion: 6000.0.1f1\n",
        )
        .write("Assets/boat.fbx", "fbx")
        .write(
            "Assets/boat.fbx.meta",
            "guid: 4444dddd000000000000000000000000\n",
        )
        .commit_all("one");
        let r = crate::repo::open(repo.path()).unwrap();
        let empty = r.cache_stats();
        assert_eq!(
            (empty.meta_files, empty.model_infos, empty.guid_index_bytes),
            (0, 0, 0)
        );
        assert!(empty.guid_index_file.ends_with("guid-index"));
        assert_eq!(empty.commit_graph_bytes, None);

        r.model_info(None, "Assets/boat.fbx", &Version::Head)
            .unwrap();
        crate::unity_yaml::repo_guid_index(&r);
        repo.git(&["commit-graph", "write", "--reachable"]);
        let used = r.cache_stats();
        assert_eq!(used.meta_files, 1);
        assert_eq!(used.model_infos, 1);
        assert!(used.guid_index_bytes > 0);
        assert!(used.commit_graph_bytes.is_some_and(|b| b > 0));

        r.clear_unity_caches().unwrap();
        let cleared = r.cache_stats();
        assert_eq!(
            (
                cleared.meta_files,
                cleared.model_infos,
                cleared.commit_scans,
                cleared.meta_blobs,
                cleared.guid_index_bytes
            ),
            (0, 0, 0, 0, 0)
        );
    }

    #[test]
    fn clear_caches_drops_previews_and_unity_refs_but_not_gits_data() {
        let repo = TestRepo::init();
        repo.write(
            "ProjectSettings/ProjectVersion.txt",
            "m_EditorVersion: 6000.0.1f1\n",
        )
        .write(
            "Assets/Room.unity",
            "%YAML 1.1\n--- !u!1 &1\nGameObject:\n  m_Name: Wall\n",
        )
        .write(
            "Assets/Room.unity.meta",
            "guid: 5555eeee000000000000000000000000\n",
        )
        .commit_all("one");
        repo.git(&["commit-graph", "write", "--reachable"]);
        let r = crate::repo::open(repo.path()).unwrap();
        r.model_info(None, "Assets/Room.unity", &Version::Head)
            .unwrap();
        crate::unity_yaml::repo_guid_index(&r);
        let used = r.repo_cache();
        assert!(used.preview_bytes > 0 && used.unity_bytes > 0, "{used:?}");
        assert_eq!((used.preview_models, used.meta_files), (1, 1));

        r.clear_caches().unwrap();
        let cleared = r.repo_cache();
        assert_eq!((cleared.preview_bytes, cleared.unity_bytes), (0, 0));
        assert!(r.cache_stats().commit_graph_bytes.is_some_and(|b| b > 0));
    }

    #[test]
    fn keeps_scene_infos_at_commits_across_restarts_until_cleared() {
        let repo = TestRepo::init();
        repo.write(
            "Assets/Room.unity",
            "%YAML 1.1\n--- !u!1 &1\nGameObject:\n  m_Name: Wall\n  m_Component:\n  - component: {fileID: 2}\n--- !u!4 &2\nTransform:\n  m_GameObject: {fileID: 1}\n  m_Father: {fileID: 0}\n",
        )
        .commit_all("one");
        let first = crate::repo::open(repo.path()).unwrap();
        let built = first
            .model_info(None, "Assets/Room.unity", &Version::Head)
            .unwrap();
        first
            .model_info(None, "Assets/Room.unity", &Version::Worktree)
            .unwrap();
        assert_eq!(first.cache_stats().preview_models, 1, "only the commit's");

        let restarted = crate::repo::open(repo.path()).unwrap();
        let stats = restarted.cache_stats();
        assert_eq!(stats.preview_models, 1);
        assert!(stats.preview_bytes > 0);
        assert!(stats.preview_cache_path.ends_with("cache"));
        assert_eq!(
            restarted
                .model_info(None, "Assets/Room.unity", &Version::Head)
                .unwrap(),
            built
        );

        restarted.clear_preview_cache().unwrap();
        let cleared = restarted.cache_stats();
        assert_eq!(
            (
                cleared.preview_models,
                cleared.preview_bytes,
                cleared.model_infos
            ),
            (0, 0, 0)
        );
    }

    #[test]
    fn clear_preview_cache_leaves_other_repos_in_memory_textures_warm() {
        let repo_a = TestRepo::init();
        let repo_b = TestRepo::init();
        let a = crate::repo::open(repo_a.path()).unwrap();
        let b = crate::repo::open(repo_b.path()).unwrap();
        let img =
            image::RgbaImage::from_fn(256, 64, |x, y| image::Rgba([x as u8, y as u8, 42, 255]));
        let mut png = std::io::Cursor::new(Vec::new());
        img.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let bytes = png.into_inner();
        let key_bytes = b"shared-content-for-isolation-test".to_vec();

        let from_a = a
            .preview_texture("t.png", key_bytes.clone(), 64, false, |_| Ok(bytes.clone()))
            .unwrap();
        let from_b = b
            .preview_texture("t.png", key_bytes.clone(), 64, false, |_| Ok(bytes.clone()))
            .unwrap();
        assert_eq!(from_a, from_b);

        a.clear_preview_cache().unwrap();

        let never = |_| -> Result<Vec<u8>, crate::repo::Error> {
            panic!("other repo's in-memory texture was evicted")
        };
        assert_eq!(
            b.preview_texture("t.png", key_bytes.clone(), 64, false, never)
                .unwrap(),
            from_b
        );

        let mut reloaded = false;
        let _ = a
            .preview_texture("t.png", key_bytes, 64, false, |_| {
                reloaded = true;
                Ok(bytes.clone())
            })
            .unwrap();
        assert!(reloaded, "cleared repo must reload its texture");
    }
}
