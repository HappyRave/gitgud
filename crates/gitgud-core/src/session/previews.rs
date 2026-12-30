use std::path::{Path, PathBuf};
use std::sync::Arc;

use rayon::prelude::*;

use super::Session;
use crate::repo::{Error, Repo};
use crate::task::Cancel;

fn extension(path: &str) -> &str {
    path.rsplit_once('.').map_or("", |(_, e)| e)
}

/// One side's images for [`Session::warm_textures`].
#[derive(Debug, serde::Deserialize, specta::Type)]
pub struct WarmSide {
    pub version: crate::version::Version,
    pub paths: Vec<String>,
}

/// Part of a file; see [`Session::file_range`].
#[derive(Debug, PartialEq, Eq)]
pub struct FileRange {
    pub bytes: Vec<u8>,
    /// Where `bytes` begin in the file.
    pub start: u64,
    /// The whole file's length.
    pub total: u64,
}

impl Session {
    /// See [`crate::caches::cache_stats`].
    ///
    /// # Errors
    /// [`Error::UnknownRepo`].
    pub fn cache_stats(&self, id: u32) -> Result<crate::caches::CacheStats, Error> {
        Ok(crate::caches::cache_stats(&self.get(id)?.repo))
    }

    /// See [`crate::caches::clear_unity_caches`]; returns the stats after.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or as [`crate::caches::clear_unity_caches`].
    pub fn clear_unity_caches(&self, id: u32) -> Result<crate::caches::CacheStats, Error> {
        let repo = self.get(id)?.repo;
        crate::caches::clear_unity_caches(&repo)?;
        Ok(crate::caches::cache_stats(&repo))
    }

    /// See [`crate::caches::clear_preview_cache`]; returns the stats after.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or as [`crate::caches::clear_preview_cache`].
    pub fn clear_preview_cache(&self, id: u32) -> Result<crate::caches::CacheStats, Error> {
        let repo = self.get(id)?.repo;
        crate::caches::clear_preview_cache(&repo)?;
        Ok(crate::caches::cache_stats(&repo))
    }

    /// [`crate::caches::repo_cache`] for each repo in `roots` that opens (missing folders are left
    /// out), sharing an open repo's caches when it is open.
    #[must_use]
    pub fn repo_caches(&self, roots: &[PathBuf]) -> Vec<crate::caches::RepoCache> {
        roots
            .par_iter()
            .filter_map(|root| self.repo_at(root).ok())
            .map(|repo| crate::caches::repo_cache(&repo))
            .collect()
    }

    /// [`crate::caches::clear_caches`] for the repo at `root`; returns its caches after.
    ///
    /// # Errors
    /// As [`crate::repo::open`] and [`crate::caches::clear_caches`].
    pub fn clear_caches_at(&self, root: &Path) -> Result<crate::caches::RepoCache, Error> {
        let repo = self.repo_at(root)?;
        crate::caches::clear_caches(&repo)?;
        Ok(crate::caches::repo_cache(&repo))
    }

    /// See [`Repo::composition`].
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or as [`Repo::composition`].
    pub fn composition(&self, id: u32) -> Result<crate::composition::Composition, Error> {
        self.get(id)?.repo.composition()
    }

    /// See [`Repo::disk_space`]. Closing the repo or measuring it again stops it.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or as [`Repo::disk_space`].
    pub fn disk_space(&self, id: u32) -> Result<crate::disk_space::DiskSpace, Error> {
        let open = self.get(id)?;
        let cancel = Cancel::default();
        open.slot.measuring.start(&cancel);
        open.repo.disk_space(&*self.git()?, &cancel)
    }

    /// The open repo at `root`, else a fresh one, without touching the open one's caches.
    fn repo_at(&self, root: &Path) -> Result<Arc<Repo>, Error> {
        Ok(self.lookup_open_or_fresh(root, false)?.0)
    }

    /// Prepares each side's images for 3D previews in the background, as
    /// the protocol will be asked for them (`max=…`, `gpu=bc`), so opening a scene finds
    /// them ready. Best effort: an image that can't be read now is left for that request
    /// to report; nothing is downloaded from LFS here.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`].
    pub fn warm_textures(
        &self,
        id: u32,
        sides: Vec<WarmSide>,
        max: u32,
        bc: bool,
    ) -> Result<(), Error> {
        let open = self.get(id)?;
        let repo = open.repo;
        let cancel = Cancel::default();
        open.slot.warming.start(&cancel);
        let items: Vec<(crate::image::Version, String)> = sides
            .into_iter()
            .flat_map(|s| s.paths.into_iter().map(move |p| (s.version.clone(), p)))
            .collect();
        std::thread::spawn(move || {
            let threads = std::thread::available_parallelism()
                .map_or(1, std::num::NonZero::get)
                .min(2);
            let chunk = items.len().div_ceil(threads).max(1);
            std::thread::scope(|s| {
                for part in items.chunks(chunk) {
                    let (repo, cancel) = (&repo, &cancel);
                    s.spawn(move || {
                        for (version, p) in part {
                            if cancel.is_cancelled() {
                                break;
                            }
                            let Ok(stored) = crate::image::stored_image(repo, p, version) else {
                                continue;
                            };
                            let _ =
                                crate::image::preview_texture(repo, p, stored, max, bc, |stored| {
                                    repo.lfs_resolve_with_fetch(None, p, stored, 0)
                                });
                        }
                    });
                }
            });
        });
        Ok(())
    }

    /// Image `path` at `version` as git stores it (its content, or its LFS pointer).
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or as [`crate::image::stored_image`].
    pub fn stored_image(
        &self,
        id: u32,
        path: &str,
        version: &crate::image::Version,
    ) -> Result<Vec<u8>, Error> {
        crate::image::stored_image(&self.get(id)?.repo, path, version)
    }

    /// Image `path` for 3D previews ([`crate::image::preview_texture`]), `stored` being what
    /// [`Session::stored_image`] read; on a miss its LFS object is fetched as
    /// [`Session::image_bytes`] does.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or as [`crate::image::preview_texture`].
    pub fn preview_texture(
        &self,
        id: u32,
        path: &str,
        stored: Vec<u8>,
        max: u32,
        bc: bool,
        fetch: bool,
    ) -> Result<crate::image::PreviewTexture, Error> {
        let repo = self.get(id)?.repo.clone();
        crate::image::preview_texture(&repo, path, stored, max, bc, |stored| {
            self.resolve_stored(id, &repo, path, stored, fetch)
        })
    }

    /// The TerrainData asset `path` at `version` as GLB ([`crate::model::terrain_glb`]), its LFS
    /// object fetched first when it is small enough and `fetch` allows.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or as [`crate::model::terrain_glb`].
    pub fn terrain_glb(
        &self,
        id: u32,
        path: &str,
        version: &crate::image::Version,
        max: u32,
        fetch: bool,
    ) -> Result<Vec<u8>, Error> {
        let repo = self.get(id)?.repo.clone();
        if fetch {
            self.fetch_pointed(id, &repo, path, &repo.file_at(path, version)?)?;
        }
        let _permit = crate::image::preview_permit();
        crate::model::terrain_glb(&repo, path, version, max)
    }

    /// A model file's meshes as the viewer packed them, kept in repo `id`'s preview cache
    /// under `key` (the file's content, kind and parser version, chosen by the viewer).
    ///
    /// # Errors
    /// [`Error::UnknownRepo`].
    pub fn kept_geometry(&self, id: u32, key: &str) -> Result<Option<Vec<u8>>, Error> {
        let repo = self.get(id)?.repo;
        Ok(crate::disk_cache::DiskCache::new(&repo).geometry(key))
    }

    /// Keeps `bytes` as the packed meshes for `key`; see [`Session::kept_geometry`].
    ///
    /// # Errors
    /// [`Error::UnknownRepo`].
    pub fn keep_geometry(&self, id: u32, key: &str, bytes: &[u8]) -> Result<(), Error> {
        let repo = self.get(id)?.repo;
        crate::disk_cache::DiskCache::new(&repo).put_geometry(key, bytes);
        Ok(())
    }

    /// Reads and decodes image `path` at `version` for repo `id`; LFS objects up to the
    /// auto-fetch limit are fetched first when `fetch` allows (else one not downloaded is
    /// refused).
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Refused`], [`Error::NotDownloaded`], [`Error::Read`],
    /// or [`Error::Command`].
    pub fn image_bytes(
        &self,
        id: u32,
        path: &str,
        version: &crate::image::Version,
        fetch: bool,
    ) -> Result<Vec<u8>, Error> {
        let repo = self.get(id)?.repo.clone();
        let stored = crate::image::stored_image(&repo, path, version)?;
        crate::image::decode_stored_image(&repo, path, stored, |stored| {
            self.resolve_stored(id, &repo, path, stored, fetch)
        })
    }

    /// Model `path` at `version`, LFS objects up to the auto-fetch limit fetched first
    /// when `fetch` allows (else one not downloaded is refused).
    ///
    /// # Errors
    /// As [`crate::model::model_bytes`].
    pub fn model_bytes(
        &self,
        id: u32,
        path: &str,
        version: &crate::image::Version,
        fetch: bool,
    ) -> Result<Vec<u8>, Error> {
        if crate::model::model_kind(path).is_none() {
            return Err(Error::Refused(format!("{path} is not a 3D model")));
        }
        let repo = self.get(id)?.repo.clone();
        let stored = repo.file_at(path, version)?;
        let bytes = self.resolve_stored(id, &repo, path, stored, fetch)?;
        if crate::model::model_kind(path) != Some(crate::model::ModelKind::UnityMesh) {
            return Ok(bytes);
        }
        let _permit = crate::image::preview_permit();
        crate::model::served_model(path, bytes)
    }

    /// `path` at `version` as stored, LFS objects up to the auto-fetch limit fetched first
    /// when `fetch` allows (else one not downloaded is refused).
    ///
    /// # Errors
    /// As [`crate::preview::file_bytes`].
    pub fn file_bytes(
        &self,
        id: u32,
        path: &str,
        version: &crate::image::Version,
        fetch: bool,
    ) -> Result<Vec<u8>, Error> {
        let repo = self.get(id)?.repo.clone();
        let stored = repo.file_at(path, version)?;
        self.resolve_stored(id, &repo, path, stored, fetch)
    }

    /// At most `limit` bytes of `path` at `version` from byte `start` on, with the file's
    /// whole length: read from disk where the file is (the work tree, the LFS store), so
    /// a video plays without being loaded whole. LFS objects up to the auto-fetch limit
    /// are fetched first when `fetch` allows.
    ///
    /// # Errors
    /// As [`Session::file_bytes`], or [`Error::Read`] when the file can't be read.
    pub fn file_range(
        &self,
        id: u32,
        path: &str,
        version: &crate::image::Version,
        start: u64,
        limit: u64,
        fetch: bool,
    ) -> Result<FileRange, Error> {
        use std::io::{Read, Seek, SeekFrom};
        let repo = self.get(id)?.repo.clone();
        let file = if *version == crate::image::Version::Worktree
            && crate::worktree::worktree_has_non_pointer(repo.root(), path)
        {
            crate::paths::work_tree_path(repo.root(), path)?
        } else {
            let stored = repo.file_at(path, version)?;
            let Some((oid, _)) = crate::lfs::parse_lfs_pointer(&stored) else {
                let total = stored.len() as u64;
                let (from, to) = (start.min(total), start.saturating_add(limit).min(total));
                return Ok(FileRange {
                    bytes: stored[from as usize..to as usize].to_vec(),
                    start,
                    total,
                });
            };
            if fetch {
                self.fetch_pointed(id, &repo, path, &stored)?;
            }
            if !crate::lfs::lfs_is_hydrated(&repo, &oid) {
                // Says why: bigger than the auto-fetch limit, or not downloadable.
                repo.lfs_resolve_with_fetch(None, path, stored, 0)?;
            }
            crate::lfs::lfs_object_path(&repo, &oid)
        };
        let read = || -> std::io::Result<FileRange> {
            let mut f = std::fs::File::open(&file)?;
            let total = f.metadata()?.len();
            f.seek(SeekFrom::Start(start.min(total)))?;
            let mut bytes = Vec::new();
            f.take(limit).read_to_end(&mut bytes)?;
            Ok(FileRange {
                bytes,
                start,
                total,
            })
        };
        read().map_err(|e| Error::Read(format!("{path}: {e}")))
    }

    /// See [`crate::font::read_font`]; LFS objects up to the auto-fetch limit are fetched first.
    ///
    /// # Errors
    /// As [`Session::file_bytes`], or when the file can't be read as a font.
    pub fn font_info(
        &self,
        id: u32,
        path: &str,
        version: &crate::image::Version,
        face: u32,
    ) -> Result<crate::font::FontInfo, Error> {
        let bytes = self.file_bytes(id, path, version, true)?;
        crate::font::read_font(&bytes, face).map_err(|e| Error::Refused(format!("{path}: {e}")))
    }

    /// See [`crate::asset_info::unity_asset_info`].
    ///
    /// # Errors
    /// As [`crate::asset_info::unity_asset_info`].
    pub fn unity_asset_info(
        &self,
        id: u32,
        path: &str,
        version: &crate::image::Version,
    ) -> Result<crate::asset_info::UnityAssetInfo, Error> {
        crate::asset_info::unity_asset_info(&self.get(id)?.repo, path, version)
    }

    /// Writes `path` at `version` to a read-only temp copy for opening in its default
    /// app; see [`crate::open_copies::write_open_copy`].
    ///
    /// # Errors
    /// As [`Session::file_bytes`], or when the copy can't be written.
    pub fn open_copy(
        &self,
        id: u32,
        path: &str,
        version: &crate::image::Version,
        label: &str,
    ) -> Result<std::path::PathBuf, Error> {
        let bytes = self.file_bytes(id, path, version, true)?;
        crate::open_copies::write_open_copy(path, label, &bytes)
    }

    /// Resolves the repo-relative path of `reference` referred to by model `near` at `version`.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::NotInVersion`], or [`Error::Read`].
    pub fn resolve_model_ref(
        &self,
        id: u32,
        near: &str,
        reference: &str,
        version: &crate::image::Version,
    ) -> Result<String, Error> {
        let repo = self.get(id)?.repo;
        crate::model::model_reference(&repo, near, reference, version)?
            .ok_or_else(|| Error::NotInVersion(reference.to_owned()))
    }

    /// See [`crate::model::model_info`]; without `fetch`, [`crate::model::model_info_unfetched`].
    ///
    /// # Errors
    /// As [`crate::model::model_info`].
    pub fn model_info(
        &self,
        id: u32,
        path: &str,
        version: &crate::image::Version,
        fetch: bool,
    ) -> Result<Arc<crate::model::ModelInfo>, Error> {
        let repo = self.get(id)?.repo.clone();
        if !fetch {
            return crate::model::model_info_unfetched(&repo, path, version);
        }
        let git = self.git().ok();
        let info = crate::model::model_info(&repo, git.as_deref(), path, version)?;
        if info.kind == crate::model::ModelKind::Prefab {
            self.prefetch_scene_lfs(id, version, &info);
        }
        Ok(info)
    }

    /// Decodes sound file `path` at `version`; LFS objects up to the auto-fetch limit
    /// are fetched first.
    ///
    /// # Errors
    /// As [`Session::file_bytes`], or when the file can't be decoded.
    pub fn audio_info(
        &self,
        id: u32,
        path: &str,
        version: &crate::image::Version,
    ) -> Result<crate::audio::AudioInfo, Error> {
        let bytes = self.file_bytes(id, path, version, true)?;
        crate::audio::read_audio(bytes, extension(path))
            .map_err(|e| Error::Refused(format!("{path}: {e}")))
    }

    /// Codec, size, fps and bitrate of the MP4 / MOV at `path` and `version`; LFS
    /// objects up to the auto-fetch limit are fetched first.
    ///
    /// # Errors
    /// As [`Session::file_bytes`], or when the file isn't an MP4 / MOV.
    pub fn video_info(
        &self,
        id: u32,
        path: &str,
        version: &crate::image::Version,
    ) -> Result<crate::video::VideoInfo, Error> {
        let refused = |e: String| Error::Refused(format!("{path}: {e}"));
        let repo = self.get(id)?.repo.clone();
        // A file on disk is read by its boxes, never whole.
        if let Some(file) = crate::preview::local_file(&repo, path, version)? {
            return crate::video::read_video_file(&file).map_err(refused);
        }
        let bytes = self.file_bytes(id, path, version, true)?;
        crate::video::read_video(&bytes).map_err(refused)
    }

    /// Sound file `path` at `version` decoded to WAV, for formats the webview can't play.
    ///
    /// # Errors
    /// As [`Session::audio_info`].
    pub fn audio_wav(
        &self,
        id: u32,
        path: &str,
        version: &crate::image::Version,
        fetch: bool,
    ) -> Result<Vec<u8>, Error> {
        let bytes = self.file_bytes(id, path, version, fetch)?;
        let _permit = crate::image::preview_permit();
        crate::audio::to_wav(bytes, extension(path))
            .map_err(|e| Error::Refused(format!("{path}: {e}")))
    }

    /// See [`crate::model::inline_mesh`]; LFS objects are fetched only with `fetch`.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or as [`crate::model::inline_mesh`].
    pub fn inline_mesh(
        &self,
        id: u32,
        path: &str,
        version: &crate::image::Version,
        mesh: &str,
        fetch: bool,
    ) -> Result<Vec<u8>, Error> {
        let repo = self.get(id)?.repo.clone();
        let git = self.git().ok().filter(|_| fetch);
        crate::model::inline_mesh(&repo, git.as_deref(), path, version, mesh)
    }

    /// See [`crate::model::inline_meshes`]; LFS objects are fetched only with `fetch`.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or as [`crate::model::inline_meshes`].
    pub fn inline_meshes(
        &self,
        id: u32,
        path: &str,
        version: &crate::image::Version,
        meshes: &[&str],
        fetch: bool,
    ) -> Result<Vec<u8>, Error> {
        let repo = self.get(id)?.repo.clone();
        let git = self.git().ok().filter(|_| fetch);
        crate::model::inline_meshes(&repo, git.as_deref(), path, version, meshes)
    }

    /// See [`crate::model::clip_curves`].
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or as [`crate::model::clip_curves`].
    pub fn clip_curves(
        &self,
        id: u32,
        path: &str,
        before: Option<&crate::image::Version>,
        after: &crate::image::Version,
    ) -> Result<crate::model::ClipCurves, Error> {
        let repo = self.get(id)?.repo.clone();
        crate::model::clip_curves(&repo, self.git().ok().as_deref(), path, before, after)
    }

    /// See [`crate::model::clip_users`].
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or as [`crate::model::clip_users`].
    pub fn clip_users(
        &self,
        id: u32,
        path: &str,
        version: &crate::image::Version,
    ) -> Result<Vec<String>, Error> {
        let repo = self.get(id)?.repo.clone();
        crate::model::clip_users(&repo, &*self.git()?, path, version)
    }

    /// See [`crate::model::sprite_sheet`].
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or as [`crate::model::sprite_sheet`].
    pub fn sprite_sheet(
        &self,
        id: u32,
        texture: &str,
        before: Option<&crate::image::Version>,
        after: &crate::image::Version,
    ) -> Result<crate::model::SpriteSheet, Error> {
        crate::model::sprite_sheet(&self.get(id)?.repo, texture, before, after)
    }

    /// See [`crate::model::data_tables`].
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or as [`crate::model::data_tables`].
    pub fn data_tables(
        &self,
        id: u32,
        path: &str,
        before: Option<&crate::image::Version>,
        after: &crate::image::Version,
    ) -> Result<crate::model::DataTables, Error> {
        let repo = self.get(id)?.repo.clone();
        crate::model::data_tables(&repo, self.git().ok().as_deref(), path, before, after)
    }

    /// See [`crate::model::material_view`].
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or as [`crate::model::material_view`].
    pub fn material_view(
        &self,
        id: u32,
        path: &str,
        version: &crate::image::Version,
    ) -> Result<crate::model::MaterialView, Error> {
        let repo = self.get(id)?.repo.clone();
        crate::model::material_view(&repo, self.git().ok().as_deref(), path, version)
    }

    /// See [`crate::model::material_users`].
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or as [`crate::model::material_users`].
    pub fn material_users(
        &self,
        id: u32,
        path: &str,
        version: &crate::image::Version,
    ) -> Result<Vec<String>, Error> {
        let repo = self.get(id)?.repo.clone();
        crate::model::material_users(&repo, &*self.git()?, path, version)
    }
}
