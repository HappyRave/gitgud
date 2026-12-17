mod anim;
pub(crate) mod cache;
mod curves;
pub(crate) mod guids;
mod material;
mod mesh_asset;
mod meta;
mod prefab;
mod scriptable;
mod serialized;
mod sprites;
mod terrain;
mod terrain_glb;
pub(crate) mod tree;
mod yaml;

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

pub use anim::{ClipSource, SceneClip, Track};
pub use curves::{ClipCurves, CurveKey, CurveTrack, FlipbookTrack};
pub use material::{Material, MaterialProperty, MaterialView};
pub use prefab::{MeshRef, ModelNode, ModelScene};
pub use sprites::{Sprite, SpriteChange, SpriteSheet};

use crate::cli::GitCli;
use crate::image::Version;
use crate::repo::{Error, Repo};
use crate::sync::lock;
use crate::table::{Table, TableDiff};
use guids::Guids;
use meta::Meta;
use tree::Files;

/// The tables of a data file, compared across two versions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
pub struct DataTables {
    /// "CSV", "JSON", "ScriptableObject · BoatDatabase"...
    pub kind: String,
    /// The earlier version had the file, so rows carry changes.
    pub compared: bool,
    pub tables: Vec<TableDiff>,
}

/// How many users of a material the "Your mesh" list offers.
pub const MAX_USERS: usize = 50;

/// The kinds of 3D asset the viewer opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ModelKind {
    Fbx,
    Obj,
    Gltf,
    Glb,
    Prefab,
    /// A Unity `Mesh` saved as `.asset`; served converted to GLB.
    #[serde(rename = "asset")]
    UnityMesh,
}

/// The kind of 3D asset `path` is, by extension.
#[must_use]
pub fn model_kind(path: &str) -> Option<ModelKind> {
    let ext = Path::new(path).extension()?.to_str()?.to_ascii_lowercase();
    Some(match ext.as_str() {
        "fbx" => ModelKind::Fbx,
        "obj" => ModelKind::Obj,
        "gltf" => ModelKind::Gltf,
        "glb" => ModelKind::Glb,
        "prefab" | "unity" => ModelKind::Prefab,
        "asset" => ModelKind::UnityMesh,
        _ => return None,
    })
}

/// Model `path`'s bytes (its LFS object in place) as served: a Unity Mesh `.asset`
/// converted to GLB, other files as they are.
///
/// # Errors
/// [`Error::Read`] when a Mesh `.asset` can't be converted.
pub fn served_model(path: &str, bytes: Vec<u8>) -> Result<Vec<u8>, Error> {
    if model_kind(path) != Some(ModelKind::UnityMesh) {
        return Ok(bytes);
    }
    mesh_asset::mesh_asset_to_glb(&String::from_utf8_lossy(&bytes))
        .map_err(|e| Error::Read(format!("{path}: {e}")))
}

/// The MIME type a model file is served with.
#[must_use]
pub fn model_mime(kind: ModelKind) -> &'static str {
    match kind {
        ModelKind::Gltf => "model/gltf+json",
        ModelKind::Glb | ModelKind::UnityMesh => "model/gltf-binary",
        ModelKind::Obj | ModelKind::Prefab => "text/plain; charset=utf-8",
        ModelKind::Fbx => "application/octet-stream",
    }
}

/// What the viewer needs besides the model file itself.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ModelInfo {
    pub kind: ModelKind,
    /// A name for the model file's content at this version, for reusing what the
    /// viewer loaded: a blob id, or the size and time of a work-tree file.
    pub key: Option<String>,
    pub materials: Vec<Material>,
    /// Material name inside the model → index in `materials`, from the
    /// importer's material remapping.
    pub remaps: BTreeMap<String, usize>,
    /// The importer's scale on top of the file's own units.
    pub scale: f32,
    /// A prefab's GameObjects, nested prefabs and variants applied.
    pub scene: Option<ModelScene>,
    /// Gitignored files used from disk (asset packs kept out of git): the same in every version.
    pub from_disk: usize,
    /// For a scene or prefab, the infos of the model files it draws, by path, so the
    /// viewer doesn't ask for each; a file that can't be read is left out.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub models: BTreeMap<String, Arc<ModelInfo>>,
}

/// Keep at least the active scene however big; older ones drop past the byte budget.
const KEPT_INLINE_SOURCES: usize = 1;
/// More files are kept, least recently used dropped first, while their text stays under this.
const KEPT_INLINE_BYTES: usize = 128 << 20;

/// A file being read for its inline meshes, or read: requests for the same file wait
/// on its slot, others go ahead.
pub(crate) type InlineSlot = Arc<std::sync::Mutex<Option<Arc<InlineSource>>>>;

#[derive(Default)]
pub(crate) struct InlineSourcesCache(pub Vec<(String, InlineSlot)>);

/// A scene, prefab or Mesh `.asset` read for its meshes, with where each Mesh document is.
pub(crate) struct InlineSource {
    text: String,
    meshes: HashMap<String, Range<usize>>,
}

impl InlineSource {
    fn new(bytes: Vec<u8>) -> Self {
        let text = String::from_utf8(bytes)
            .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned());
        let meshes = mesh_asset::mesh_documents(&text);
        Self { text, meshes }
    }

    /// The Mesh document with `fileID` `id`.
    fn mesh(&self, id: &str) -> Option<&str> {
        self.meshes.get(id).map(|r| &self.text[r.clone()])
    }

    /// Mesh `id` of this file (`path`) as GLB.
    fn glb(&self, path: &str, id: &str) -> Result<Vec<u8>, Error> {
        let doc = self
            .mesh(id)
            .ok_or_else(|| Error::Refused(format!("{path} has no Mesh &{id}")))?;
        mesh_asset::mesh_asset_to_glb(doc)
            .map_err(|e| Error::Read(format!("{path} › Mesh &{id}: {e}")))
    }
}

impl Repo {
    /// The bytes of model `path` at `version`, LFS pointers swapped for their
    /// objects (fetched up to `auto_fetch_max_bytes`).
    ///
    /// # Errors
    /// [`Error::Refused`] when `path` isn't a model or isn't in that version, or
    /// its LFS object isn't downloaded; [`Error::Read`] otherwise.
    pub fn model_bytes(
        &self,
        git: Option<&GitCli>,
        path: &str,
        version: &Version,
        auto_fetch_max_bytes: u64,
    ) -> Result<Vec<u8>, Error> {
        if model_kind(path).is_none() {
            return Err(Error::Refused(format!("{path} is not a 3D model")));
        }
        let bytes = self.file_at(path, version)?;
        let bytes = self.lfs_resolve_with_fetch(git, path, bytes, auto_fetch_max_bytes)?;
        served_model(path, bytes)
    }

    /// The Mesh document `id` stored inside the scene or prefab `path` at `version`,
    /// as GLB.
    ///
    /// # Errors
    /// [`Error::Refused`] when the file isn't in that version or has no such Mesh;
    /// [`Error::Read`] when the mesh can't be converted.
    pub fn inline_mesh(
        &self,
        git: Option<&GitCli>,
        path: &str,
        version: &Version,
        id: &str,
    ) -> Result<Vec<u8>, Error> {
        let source = self.inline_source(git, path, version)?;
        let _permit = crate::image::preview_permit();
        source.glb(path, id)
    }

    /// Several Mesh documents of the scene or prefab `path` at `version` in one
    /// answer, in the order of `ids`: per mesh a status byte (1: GLB, 0: why it
    /// couldn't be read), then the `fileID` and the GLB or the reason, each as a
    /// little-endian `u32` length and its bytes.
    ///
    /// # Errors
    /// [`Error::Refused`] when the file isn't in that version.
    pub fn inline_meshes(
        &self,
        git: Option<&GitCli>,
        path: &str,
        version: &Version,
        ids: &[&str],
    ) -> Result<Vec<u8>, Error> {
        fn put(out: &mut Vec<u8>, bytes: &[u8]) {
            let len = u32::try_from(bytes.len()).expect("a mesh is under 4 GiB");
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(bytes);
        }
        let source = self.inline_source(git, path, version)?;
        let _permit = crate::image::preview_permit();
        let mut out = Vec::new();
        for id in ids {
            let (ok, payload) = match source.glb(path, id) {
                Ok(glb) => (1u8, glb),
                Err(e) => (0u8, e.to_string().into_bytes()),
            };
            out.push(ok);
            put(&mut out, id.as_bytes());
            put(&mut out, &payload);
        }
        Ok(out)
    }

    /// The scene or prefab `path` at `version`, indexed for its meshes; kept for both
    /// sides of a compare, since a scene's meshes are requested all at once.
    fn inline_source(
        &self,
        git: Option<&GitCli>,
        path: &str,
        version: &Version,
    ) -> Result<Arc<InlineSource>, Error> {
        let key = format!("{path}@{version:?}");
        let cache = self.caches.get::<InlineSourcesCache>();
        let slot = {
            let mut kept = lock(&cache);
            let slot = match kept.0.iter().position(|(k, _)| *k == key) {
                Some(at) => kept.0.remove(at).1,
                None => InlineSlot::default(),
            };
            kept.0.push((key, slot.clone()));
            slot
        };
        // Held while loading, so the burst of requests for this file reads it once.
        let mut source = lock(&slot);
        if let Some(s) = source.as_ref() {
            return Ok(s.clone());
        }
        let loaded = self.file_at(path, version).and_then(|raw| {
            self.lfs_resolve_with_fetch(git, path, raw, crate::lfs::AUTO_FETCH_MAX_BYTES)
        });
        let bytes = match loaded {
            Ok(bytes) => bytes,
            Err(e) => {
                drop(source);
                let mut kept = lock(&cache);
                kept.0.retain(|(_, s)| {
                    !(Arc::ptr_eq(s, &slot) && s.try_lock().is_ok_and(|g| g.is_none()))
                });
                return Err(e);
            }
        };
        let s = {
            let _permit = crate::image::preview_permit();
            Arc::new(InlineSource::new(bytes))
        };
        *source = Some(s.clone());
        drop(source);
        {
            let mut kept = lock(&cache);
            let mut total = 0;
            for at in (0..kept.0.len()).rev() {
                total += kept.0[at]
                    .1
                    .try_lock()
                    .ok()
                    .and_then(|g| g.as_ref().map(|g| g.text.len()))
                    .unwrap_or(0);
                if at + KEPT_INLINE_SOURCES < kept.0.len() && total > KEPT_INLINE_BYTES {
                    kept.0.drain(..=at);
                    break;
                }
            }
        }
        Ok(s)
    }

    /// The repo path of the file model `near` refers to as `reference` at `version`.
    ///
    /// # Errors
    /// [`Error::Read`] when the version can't be listed.
    pub fn model_reference(
        &self,
        near: &str,
        reference: &str,
        version: &Version,
    ) -> Result<Option<String>, Error> {
        Files::new(self, version).map(|f| f.find_near(reference, near))
    }

    /// Materials, remaps and scale for model `path` at `version`. Files stored
    /// in LFS are read from their objects; with `git`, objects up to the
    /// auto-fetch limit are downloaded first. Results are kept: a commit's for
    /// good, the index's and work tree's until the next refresh.
    ///
    /// # Errors
    /// [`Error::Refused`] when `path` isn't a model or an LFS object it needs
    /// isn't downloaded; [`Error::Read`] when the version can't be read.
    pub fn model_info(
        &self,
        git: Option<&GitCli>,
        path: &str,
        version: &Version,
    ) -> Result<Arc<ModelInfo>, Error> {
        self.model_info_kept(git, path, version, true, None)
    }

    /// As [`Repo::model_info`], downloading nothing. A kept result is used, but one
    /// read here isn't kept: files not downloaded may be missing from it.
    ///
    /// # Errors
    /// As [`Repo::model_info`].
    pub fn model_info_unfetched(
        &self,
        path: &str,
        version: &Version,
    ) -> Result<Arc<ModelInfo>, Error> {
        self.model_info_kept(None, path, version, false, None)
    }

    fn model_info_kept(
        &self,
        git: Option<&GitCli>,
        path: &str,
        version: &Version,
        keep: bool,
        preloaded_meta: Option<Arc<Meta>>,
    ) -> Result<Arc<ModelInfo>, Error> {
        let kind =
            model_kind(path).ok_or_else(|| Error::Refused(format!("{path} is not a 3D model")))?;
        let origin = tree::origin(self, version)?;
        let infos = self.caches.get_unity::<cache::InfoCache>();
        let generation = {
            let mut kept = lock(&infos);
            if let Some(hit) = kept.get(path, &origin) {
                return Ok(hit);
            }
            kept.generation()
        };
        // Building a scene or prefab is the slow part, and a commit's never changes.
        let disk = match &origin {
            cache::Origin::Tree(tree) if kind == ModelKind::Prefab => {
                Some((crate::disk_cache::DiskCache::new(self), tree.to_string()))
            }
            _ => None,
        };
        let info = match disk
            .as_ref()
            .and_then(|(d, tree)| d.model_info::<ModelInfo>(tree, path))
        {
            Some(hit) => hit,
            None => {
                let info = self.read_model_info(git, path, version, kind, preloaded_meta)?;
                if !keep {
                    return Ok(Arc::new(info));
                }
                // Gitignored files read from disk aren't fixed by the commit.
                if let Some((d, tree)) = &disk
                    && info.from_disk == 0
                {
                    d.put_model_info(tree, path, &info);
                }
                info
            }
        };
        let arc = Arc::new(info);
        lock(&infos).put(path, origin, arc.clone(), generation);
        Ok(arc)
    }

    /// The curves of the `.anim` at `path`, compared between `before` (when the file
    /// is there) and `after`.
    ///
    /// # Errors
    /// [`Error::Refused`] when `after` has no such clip.
    pub fn clip_curves(
        &self,
        git: Option<&GitCli>,
        path: &str,
        before: Option<&Version>,
        after: &Version,
    ) -> Result<ClipCurves, Error> {
        let missing = || Error::Refused(format!("{path} isn't in that version"));
        let after_files = Files::new(self, after)?.with_git(git);
        let after_text = after_files.read_text(path)?.ok_or_else(missing)?;
        let after_guids = Guids::new(&after_files);
        let Some(v) = before else {
            return curves::clip_curves(None, (&after_text, &after_guids), path);
        };
        // An unreadable earlier version is reported beside the shown one, not as "added".
        let compared = Files::new(self, v).and_then(|f| {
            let f = f.with_git(git);
            let text = f.read_text(path)?;
            let guids = Guids::new(&f);
            curves::clip_curves(
                text.as_deref().zip(Some(&guids)),
                (&after_text, &after_guids),
                path,
            )
        });
        compared.or_else(|e| {
            let mut alone = curves::clip_curves(None, (&after_text, &after_guids), path)?;
            alone.before_error = Some(e.to_string());
            Ok(alone)
        })
    }

    /// Prefabs whose Animator plays the clip at `path` in `version`: controllers (and
    /// override controllers) naming its GUID, then prefabs naming theirs; prefabs
    /// first found first, at most [`MAX_USERS`].
    ///
    /// # Errors
    /// As [`Repo::material_users`].
    pub fn clip_users(
        &self,
        git: &GitCli,
        path: &str,
        version: &Version,
    ) -> Result<Vec<String>, Error> {
        let files = Files::new(self, version)?;
        let mut users = Vec::new();
        'outer: for controller in self.files_naming(
            git,
            &files,
            path,
            version,
            &["*.controller", "*.overrideController"],
        )? {
            for prefab in self.files_naming(git, &files, &controller, version, &["*.prefab"])? {
                if !users.contains(&prefab) {
                    users.push(prefab);
                    if users.len() >= MAX_USERS {
                        break 'outer;
                    }
                }
            }
        }
        Ok(users)
    }

    /// Files matching `globs` in `version` whose text names the GUID of `asset`
    /// (read from its `.meta`), found with `git grep`.
    fn files_naming(
        &self,
        git: &GitCli,
        files: &Files<'_>,
        asset: &str,
        version: &Version,
        globs: &[&str],
    ) -> Result<Vec<String>, Error> {
        let Some(guid) = files
            .read_text(&format!("{asset}.meta"))?
            .as_deref()
            .and_then(Meta::guid_only)
        else {
            return Ok(Vec::new());
        };
        if matches!(version, Version::Yours | Version::Theirs | Version::Draft) {
            let mut hits = Vec::new();
            for p in files.paths() {
                let matches_glob = globs.iter().any(|g| {
                    let ext = g.strip_prefix('*').unwrap_or(g);
                    p.ends_with(ext)
                });
                if matches_glob
                    && files
                        .read_text(p)?
                        .is_some_and(|t| t.contains(guid.as_str()))
                {
                    hits.push(p.clone());
                }
            }
            return Ok(hits);
        }
        let rev = match version {
            Version::Head => Some("HEAD".to_owned()),
            Version::Commit(id) => Some(id.clone()),
            Version::Parent(id) => Some(format!("{id}^")),
            _ => None,
        };
        let mut args = vec!["grep", "-l", "-F", "-e", guid.as_str()];
        if matches!(version, Version::Index) {
            args.push("--cached");
        }
        if let Some(r) = &rev {
            args.push(r);
        }
        args.push("--");
        args.extend(globs);
        let (code, out, err) = git.run_status(self.root(), &args, None)?;
        if code > 1 {
            return Err(Error::Command {
                command: "git grep".into(),
                message: err.trim().to_owned(),
            });
        }
        let prefix = rev.map(|r| format!("{r}:")).unwrap_or_default();
        Ok(out
            .lines()
            .map(|l| l.strip_prefix(&prefix).unwrap_or(l).to_owned())
            .collect())
    }

    /// The sprites of `texture` (an image path) from its `.meta` at `after`, compared
    /// with `before` when that version has the `.meta`.
    ///
    /// # Errors
    /// [`Error::Read`] when a version can't be listed.
    pub fn sprite_sheet(
        &self,
        texture: &str,
        before: Option<&Version>,
        after: &Version,
    ) -> Result<SpriteSheet, Error> {
        let meta = format!("{texture}.meta");
        let read = |v: &Version| -> Result<Option<(String, Vec<sprites::Sprite>)>, Error> {
            Ok(Files::new(self, v)?
                .read_text(&meta)?
                .map(|t| sprites::read_sprites(&t)))
        };
        let (mode, after_sprites) = read(after)?.unwrap_or_else(|| ("none".into(), Vec::new()));
        let before_sprites = match before {
            Some(v) => read(v)?.map(|(_, s)| s),
            None => None,
        };
        Ok(SpriteSheet {
            changes: before_sprites
                .as_deref()
                .map(|b| sprites::diff_sprites(b, &after_sprites))
                .unwrap_or_default(),
            mode,
            before: before_sprites,
            after: after_sprites,
        })
    }

    /// The tables in a CSV / TSV / JSON file or a ScriptableObject `.asset`, compared
    /// between `before` (when the file is there) and `after`.
    ///
    /// # Errors
    /// [`Error::Refused`] when `after` has no such file or it can't be read as tables.
    pub fn data_tables(
        &self,
        git: Option<&GitCli>,
        path: &str,
        before: Option<&Version>,
        after: &Version,
    ) -> Result<DataTables, Error> {
        let read_with = |files: Option<Files<'_>>,
                         version: &Version|
         -> Result<(String, Vec<Table>), Error> {
            let lower = path.to_ascii_lowercase();
            if lower.ends_with(".asset") || lower.ends_with(".spriteatlas") {
                let files = match files {
                    Some(f) => f.with_git(git),
                    None => Files::new(self, version)?.with_git(git),
                };
                let text = files
                    .read_text(path)?
                    .ok_or_else(|| Error::Refused(format!("{path} isn't in that version")))?;
                return scriptable::scriptable_tables(&text, path, &Guids::new(&files));
            }
            let bytes = self.file_bytes(git, path, version, crate::lfs::AUTO_FETCH_MAX_BYTES)?;
            let tables = crate::table::read_tables(&bytes, path)
                .map_err(|e| Error::Refused(format!("{path}: {e}")))?;
            let ext = path.rsplit_once('.').map_or("", |(_, e)| e);
            Ok((ext.to_ascii_uppercase(), tables))
        };
        let (kind, after_tables) = read_with(None, after)?;
        let before_tables = match before {
            Some(v) => match Files::new(self, v) {
                Ok(f) if f.contains(path) => Some(read_with(Some(f), v)?.1),
                _ => None,
            },
            None => None,
        };
        Ok(DataTables {
            kind,
            compared: before_tables.is_some(),
            tables: crate::table::diff_tables(before_tables.as_deref(), &after_tables),
        })
    }

    /// Every property, keyword and the render queue of the `.mat` at `path`.
    ///
    /// # Errors
    /// [`Error::Refused`] when it isn't in that version or holds no material.
    pub fn material_view(
        &self,
        git: Option<&GitCli>,
        path: &str,
        version: &Version,
    ) -> Result<MaterialView, Error> {
        let files = Files::new(self, version)?.with_git(git);
        MaterialView::load(path, &Guids::new(&files))
    }

    /// Prefabs and models that use the material at `path` in `version`, prefabs
    /// first, at most [`MAX_USERS`]: files naming its GUID, found with `git grep`.
    ///
    /// # Errors
    /// [`Error::Command`] when git grep fails; [`Error::Read`] when the version can't be read.
    pub fn material_users(
        &self,
        git: &GitCli,
        path: &str,
        version: &Version,
    ) -> Result<Vec<String>, Error> {
        let files = Files::new(self, version)?;
        let globs = [
            "*.prefab",
            "*.fbx.meta",
            "*.obj.meta",
            "*.gltf.meta",
            "*.glb.meta",
        ];
        let mut users: Vec<String> = self
            .files_naming(git, &files, path, version, &globs)?
            .into_iter()
            .map(|l| l.strip_suffix(".meta").map_or(l.clone(), str::to_owned))
            .collect();
        users.sort_by_key(|p| (!p.ends_with(".prefab"), p.clone()));
        users.truncate(MAX_USERS);
        Ok(users)
    }

    /// The infos of the model files `scene` draws or takes clips from, read on a few
    /// threads; files that can't be read are left out (the viewer asks and shows why).
    fn used_model_infos(
        &self,
        git: Option<&GitCli>,
        scene: &ModelScene,
        version: &Version,
        metas: &HashMap<String, Arc<Meta>>,
    ) -> BTreeMap<String, Arc<ModelInfo>> {
        let mut paths: Vec<&str> = scene
            .nodes
            .iter()
            .filter_map(|n| match &n.mesh {
                Some(MeshRef::Asset { path, .. }) => Some(path.as_str()),
                _ => None,
            })
            .chain(scene.clips.iter().filter_map(|c| match &c.source {
                ClipSource::Model { path, .. } => Some(path.as_str()),
                ClipSource::Curves { .. } => None,
            }))
            .filter(|p| model_kind(p).is_some_and(|k| k != ModelKind::Prefab))
            .collect();
        paths.sort_unstable();
        paths.dedup();
        let threads = std::thread::available_parallelism()
            .map_or(1, std::num::NonZero::get)
            .min(8);
        let chunk = paths.len().div_ceil(threads).max(1);
        std::thread::scope(|s| {
            let handles: Vec<_> = paths
                .chunks(chunk)
                .map(|part| {
                    s.spawn(move || {
                        part.iter()
                            .filter_map(|p| {
                                let arc = self
                                    .model_info_kept(git, p, version, true, metas.get(*p).cloned())
                                    .ok()?;
                                Some(((*p).to_owned(), arc))
                            })
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            handles
                .into_iter()
                .flat_map(|h| h.join().expect("model info thread panicked"))
                .collect()
        })
    }

    fn read_model_info(
        &self,
        git: Option<&GitCli>,
        path: &str,
        version: &Version,
        kind: ModelKind,
        preloaded_meta: Option<Arc<Meta>>,
    ) -> Result<ModelInfo, Error> {
        let files = Files::new(self, version)?.with_git(git);
        let guids = Guids::new(&files);
        let mut info = ModelInfo {
            kind,
            key: files.key(path),
            materials: Vec::new(),
            remaps: BTreeMap::new(),
            scale: 1.0,
            scene: None,
            from_disk: 0,
            models: BTreeMap::new(),
        };
        if kind == ModelKind::Prefab {
            let (mut scene, materials, mut metas) =
                prefab::PrefabBuilder::new(&guids).build(path)?;
            let mut clips: HashMap<String, Vec<(String, ClipSource)>> = HashMap::new();
            for (node, controller) in scene
                .nodes
                .iter()
                .enumerate()
                .filter_map(|(i, n)| Some((i, n.controller.clone()?)))
                .collect::<Vec<_>>()
            {
                if !clips.contains_key(&controller) {
                    let found = anim::controller_clips(&controller, &guids, &mut metas)?;
                    clips.insert(controller.clone(), found);
                }
                for (name, source) in &clips[&controller] {
                    scene.clips.push(SceneClip {
                        node,
                        name: name.clone(),
                        source: source.clone(),
                    });
                }
            }
            info.models = self.used_model_infos(git, &scene, version, &metas);
            info.scene = Some(scene);
            info.materials = materials;
            info.from_disk = files.disk_reads();
            return Ok(info);
        }
        let parsed_meta = match preloaded_meta {
            Some(meta) => Some(meta),
            None => files
                .read_text(&format!("{path}.meta"))?
                .map(|text| Arc::new(Meta::parse(&text))),
        };
        if let Some(meta) = parsed_meta {
            info.scale = meta.global_scale;
            let mut remaps: Vec<_> = meta.material_remaps.iter().collect();
            remaps.sort_by(|a, b| a.0.cmp(b.0));
            for (name, r) in remaps {
                let m = match r
                    .guid
                    .as_deref()
                    .map(|g| guids.path(g))
                    .transpose()?
                    .flatten()
                {
                    Some(p) => Material::load(&p, &guids)?,
                    None => Material::missing(name),
                };
                info.remaps.insert(name.clone(), info.materials.len());
                info.materials.push(m);
            }
        }
        info.from_disk = files.disk_reads();
        Ok(info)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TestRepo;

    fn invalidate_worktree_model_caches(repo: &Repo) {
        if let Some(infos) = repo.caches.peek::<cache::InfoCache>() {
            infos.lock().unwrap().forget_live();
        }
        if let Some(ignored) = repo.caches.peek::<crate::repo::IgnoredCache>() {
            ignored.lock().unwrap().0.clear();
        }
        if let Some(inline) = repo.caches.peek::<InlineSourcesCache>() {
            inline.lock().unwrap().0.clear();
        }
        if let Some(listings) = repo.caches.peek::<tree::ListingsCache>() {
            listings
                .lock()
                .unwrap()
                .0
                .retain(|(origin, _)| matches!(origin, cache::Origin::Tree(_)));
        }
    }

    #[test]
    fn recognises_model_files() {
        assert_eq!(model_kind("a/Boat.FBX"), Some(ModelKind::Fbx));
        assert_eq!(model_kind("x.glb"), Some(ModelKind::Glb));
        assert_eq!(model_kind("x.prefab"), Some(ModelKind::Prefab));
        assert_eq!(model_kind("x.png"), None);
        assert_eq!(model_mime(ModelKind::Gltf), "model/gltf+json");
    }

    #[test]
    fn reads_gitignored_assets_from_disk_in_every_version() {
        let (mesh, pack) = (
            "0e5e0000000000000000000000000001",
            "9ac00000000000000000000000000002",
        );
        let prefab = |nested: &str| {
            format!(
                "%YAML 1.1\n--- !u!1001 &7000\nPrefabInstance:\n  m_Modification:\n    m_TransformParent: {{fileID: 0}}\n    m_Modifications: []\n  m_SourcePrefab: {{fileID: 100100000, guid: {nested}, type: 3}}\n"
            )
        };
        let crate_prefab = format!(
            "%YAML 1.1\n--- !u!1 &1\nGameObject:\n  m_Name: Crate\n  m_IsActive: 1\n  m_Component:\n  - component: {{fileID: 4}}\n  - component: {{fileID: 33}}\n--- !u!4 &4\nTransform:\n  m_GameObject: {{fileID: 1}}\n  m_LocalRotation: {{x: 0, y: 0, z: 0, w: 1}}\n  m_LocalPosition: {{x: 0, y: 0, z: 0}}\n  m_LocalScale: {{x: 1, y: 1, z: 1}}\n  m_Father: {{fileID: 0}}\n--- !u!33 &33\nMeshFilter:\n  m_GameObject: {{fileID: 1}}\n  m_Mesh: {{fileID: 4300000, guid: {mesh}, type: 3}}\n"
        );
        let repo = TestRepo::init();
        repo.write(
            "ProjectSettings/ProjectVersion.txt",
            "m_EditorVersion: 6000.0.1f1\n",
        )
        .write(".gitignore", "Assets/Packs\n")
        .write("Assets/Packs/Crate.prefab", &crate_prefab)
        .write("Assets/Packs/Crate.prefab.meta", &format!("guid: {pack}\n"))
        .write("Assets/Packs/crate.fbx", "fbx")
        .write("Assets/Packs/crate.fbx.meta", &format!("guid: {mesh}\n"))
        .write("Assets/Level.prefab", &prefab(pack))
        .commit_all("one");
        let r = crate::repo::open(repo.path()).unwrap();
        let head = repo.git(&["rev-parse", "HEAD"]).trim().to_owned();
        for v in [Version::Head, Version::Commit(head), Version::Worktree] {
            let info = r.model_info(None, "Assets/Level.prefab", &v).unwrap();
            let scene = info.scene.as_ref().unwrap();
            assert!(scene.missing.is_empty(), "{v:?}: {:?}", scene.missing);
            let crate_node = scene.nodes.iter().find(|n| n.name == "Crate").unwrap();
            assert!(
                matches!(&crate_node.mesh, Some(MeshRef::Asset { path, .. }) if path == "Assets/Packs/crate.fbx")
            );
            assert!(info.from_disk >= 2, "{v:?}: {}", info.from_disk);
        }
        // The pack changes on disk: the commit's scene follows after a refresh, and
        // nothing stale was kept on disk for the next session.
        repo.write(
            "Assets/Packs/Crate.prefab",
            &crate_prefab.replace("m_Name: Crate", "m_Name: Barrel"),
        );
        invalidate_worktree_model_caches(&r);
        let commit = Version::Commit(repo.git(&["rev-parse", "HEAD"]).trim().to_owned());
        let names = |r: &crate::repo::Repo| {
            let info = r.model_info(None, "Assets/Level.prefab", &commit).unwrap();
            info.scene
                .as_ref()
                .unwrap()
                .nodes
                .iter()
                .map(|n| n.name.clone())
                .collect::<Vec<_>>()
        };
        assert!(names(&r).contains(&"Barrel".to_owned()));
        let next_session = crate::repo::open(repo.path()).unwrap();
        assert!(names(&next_session).contains(&"Barrel".to_owned()));

        let key = |v: Version| {
            r.model_info(None, "Assets/Packs/crate.fbx", &v)
                .unwrap()
                .key
                .clone()
        };
        let disk = key(Version::Worktree);
        assert!(
            disk.as_deref()
                .is_some_and(|k| k.starts_with("wt:Assets/Packs/crate.fbx:"))
        );
        assert_eq!(key(Version::Head), disk, "one load serves both sides");
        let listings = || {
            r.caches
                .get::<tree::ListingsCache>()
                .lock()
                .unwrap()
                .0
                .len()
        };
        let before = listings();
        tree::Files::new(&r, &Version::Head).unwrap();
        assert_eq!(listings(), before, "a version's listing is built once");
        invalidate_worktree_model_caches(&r);
        assert!(
            r.caches
                .get::<tree::ListingsCache>()
                .lock()
                .unwrap()
                .0
                .iter()
                .all(|(o, _)| matches!(o, cache::Origin::Tree(_))),
            "the work tree's listing goes on refresh, commits' stay"
        );
        assert_eq!(
            r.file_at("Assets/Packs/crate.fbx", &Version::Head).unwrap(),
            b"fbx"
        );
        assert_eq!(
            r.caches
                .get::<crate::repo::IgnoredCache>()
                .lock()
                .unwrap()
                .0
                .get("Assets/Packs/"),
            Some(&true),
            "the ignored folder answers for its other files"
        );
        assert!(r.file_at("Assets/nothing.fbx", &Version::Head).is_err());
        repo.write("Assets/untracked.fbx", "x");
        assert!(
            !r.ignored_on_disk("Assets/untracked.fbx"),
            "untracked isn't ignored"
        );
        assert!(r.file_at("Assets/untracked.fbx", &Version::Head).is_err());
    }

    #[test]
    fn draws_meshes_stored_inside_the_scene() {
        let go = "--- !u!1 &10\nGameObject:\n  m_Name: Wall\n  m_IsActive: 1\n  m_Component:\n  - component: {fileID: 11}\n  - component: {fileID: 12}\n--- !u!4 &11\nTransform:\n  m_GameObject: {fileID: 10}\n  m_LocalRotation: {x: 0, y: 0, z: 0, w: 1}\n  m_LocalPosition: {x: 0, y: 0, z: 0}\n  m_LocalScale: {x: 1, y: 1, z: 1}\n  m_Father: {fileID: 0}\n--- !u!33 &12\nMeshFilter:\n  m_GameObject: {fileID: 10}\n  m_Mesh: {fileID: 1234}\n";
        let scene = format!(
            "%YAML 1.1\n{go}{}--- !u!104 &2\nRenderSettings:\n  m_Fog: 0\n",
            mesh_asset::tri_mesh("1234")
        );
        let repo = TestRepo::init();
        repo.write("Assets/Room.unity", &scene).commit_all("one");
        let r = crate::repo::open(repo.path()).unwrap();
        let info = r
            .model_info(None, "Assets/Room.unity", &Version::Head)
            .unwrap();
        let scene = info.scene.as_ref().unwrap();
        assert!(scene.missing.is_empty(), "{:?}", scene.missing);
        let key = mesh_asset::mesh_key(&mesh_asset::tri_mesh("1234"));
        assert_eq!(
            scene.nodes[0].mesh,
            Some(MeshRef::Inline {
                path: "Assets/Room.unity".into(),
                id: "1234".into(),
                key: key.clone(),
            })
        );
        assert_eq!(
            mesh_asset::mesh_key(&mesh_asset::tri_mesh("5678")),
            key,
            "the same mesh under another fileID"
        );
        let glb = r
            .inline_mesh(None, "Assets/Room.unity", &Version::Head, "1234")
            .unwrap();
        assert_eq!(&glb[0..4], b"glTF");
        assert_eq!(
            r.inline_mesh(None, "Assets/Room.unity", &Version::Head, "123")
                .unwrap_err()
                .to_string(),
            "Assets/Room.unity has no Mesh &123"
        );
        let bundle = r
            .inline_meshes(None, "Assets/Room.unity", &Version::Head, &["1234", "123"])
            .unwrap();
        let mut at = 0;
        let mut read = || {
            let ok = bundle[at];
            let field = |at: &mut usize| {
                let len = u32::from_le_bytes(bundle[*at..*at + 4].try_into().unwrap()) as usize;
                *at += 4 + len;
                &bundle[*at - len..*at]
            };
            at += 1;
            let id = String::from_utf8(field(&mut at).to_vec()).unwrap();
            let payload = field(&mut at).to_vec();
            (ok, id, payload)
        };
        let (ok, id, glb) = read();
        assert_eq!((ok, id.as_str(), &glb[0..4]), (1, "1234", &b"glTF"[..]));
        let (ok, id, why) = read();
        assert_eq!((ok, id.as_str()), (0, "123"));
        assert_eq!(
            String::from_utf8(why).unwrap(),
            "Assets/Room.unity has no Mesh &123"
        );
        assert_eq!(at, bundle.len());

        repo.write(
            "Assets/Room.unity",
            &format!("%YAML 1.1\n{}", mesh_asset::tri_mesh("5678")),
        );
        for _ in 0..2 {
            assert!(
                r.inline_mesh(None, "Assets/Room.unity", &Version::Head, "1234")
                    .is_ok()
            );
            assert!(
                r.inline_mesh(None, "Assets/Room.unity", &Version::Worktree, "5678")
                    .is_ok()
            );
        }
        assert_eq!(
            r.caches.get::<InlineSourcesCache>().lock().unwrap().0.len(),
            2,
            "both sides of the compare are kept"
        );
    }

    #[test]
    fn a_prefab_carries_the_infos_of_the_models_it_draws() {
        let repo = TestRepo::init();
        repo.write("Assets/boat.fbx", "fbx")
            .write(
                "Assets/boat.fbx.meta",
                "guid: 5555eeee000000000000000000000000\nModelImporter:\n  meshes:\n    globalScale: 2\n",
            )
            .write(
                "Assets/Boat.prefab",
                "%YAML 1.1\n--- !u!1 &1\nGameObject:\n  m_Name: Boat\n  m_Component:\n  - component: {fileID: 2}\n  - component: {fileID: 3}\n--- !u!4 &2\nTransform:\n  m_GameObject: {fileID: 1}\n  m_Father: {fileID: 0}\n--- !u!33 &3\nMeshFilter:\n  m_GameObject: {fileID: 1}\n  m_Mesh: {fileID: 4300000, guid: 5555eeee000000000000000000000000, type: 3}\n",
            )
            .commit_all("one");
        let r = crate::repo::open(repo.path()).unwrap();
        let info = r
            .model_info(None, "Assets/Boat.prefab", &Version::Head)
            .unwrap();
        assert_eq!(info.models.keys().collect::<Vec<_>>(), ["Assets/boat.fbx"]);
        assert_eq!(info.models["Assets/boat.fbx"].scale, 2.0);
        let kept = r
            .model_info_kept(None, "Assets/boat.fbx", &Version::Head, true, None)
            .unwrap();
        assert!(
            Arc::ptr_eq(&info.models["Assets/boat.fbx"], &kept),
            "shared with the cache, not copied"
        );
        assert!(
            r.model_info(None, "Assets/boat.fbx", &Version::Head)
                .unwrap()
                .models
                .is_empty()
        );
    }

    #[test]
    fn indexes_the_mesh_documents_of_a_scene() {
        let text = format!(
            "{}--- !u!43 &99 stripped\nMesh:\n--- !u!1 &7\nGameObject:\n  m_Name: A\n{}",
            mesh_asset::tri_mesh("7"),
            mesh_asset::tri_mesh("70")
        );
        let source = InlineSource::new(text.clone().into_bytes());
        assert_eq!(source.meshes.len(), 3, "the GameObject &7 isn't a mesh");
        assert_eq!(source.mesh("7").unwrap(), mesh_asset::tri_mesh("7"));
        assert_eq!(
            source.mesh("99").unwrap(),
            "--- !u!43 &99 stripped\nMesh:\n"
        );
        assert_eq!(source.mesh("70").unwrap(), mesh_asset::tri_mesh("70"));
        assert!(text.ends_with(source.mesh("70").unwrap()));
        assert!(source.mesh("1").is_none());
    }

    #[test]
    fn keeps_model_infos_until_the_work_tree_changes() {
        let repo = TestRepo::init();
        let meta = |scale: u32| {
            format!(
                "guid: 4444dddd000000000000000000000000\nModelImporter:\n  meshes:\n    globalScale: {scale}\n"
            )
        };
        repo.write(
            "ProjectSettings/ProjectVersion.txt",
            "m_EditorVersion: 6000.0.1f1\n",
        )
        .write("Assets/boat.fbx", "one")
        .write("Assets/boat.fbx.meta", &meta(2))
        .commit_all("one");
        let r = crate::repo::open(repo.path()).unwrap();
        let info = |v: &Version| r.model_info(None, "Assets/boat.fbx", v).unwrap();

        let head = info(&Version::Head);
        assert_eq!(head.scale, 2.0);
        let blob = repo.git(&["rev-parse", "HEAD:Assets/boat.fbx"]);
        assert_eq!(head.key.as_deref(), Some(blob.trim()));
        assert_eq!(info(&Version::Worktree).scale, 2.0);
        assert!(
            info(&Version::Worktree)
                .key
                .as_deref()
                .unwrap()
                .starts_with("wt:Assets/boat.fbx:")
        );

        repo.write("Assets/boat.fbx.meta", &meta(3));
        assert_eq!(info(&Version::Worktree).scale, 2.0, "kept until a refresh");
        invalidate_worktree_model_caches(&r);
        assert_eq!(info(&Version::Worktree).scale, 3.0);
        assert_eq!(info(&Version::Head).scale, 2.0);
        assert_eq!(
            r.caches
                .get_unity::<cache::InfoCache>()
                .lock()
                .unwrap()
                .len(),
            2
        );
    }

    #[test]
    fn compares_scriptable_object_lists_and_csv_files() {
        let script = "5555eeee000000000000000000000000";
        let prefab = "6666ffff000000000000000000000000";
        let asset = |speed: &str, extra: &str| {
            format!(
                "%YAML 1.1\n--- !u!114 &11400000\nMonoBehaviour:\n  m_ObjectHideFlags: 0\n  m_Script: {{fileID: 11500000, guid: {script}, type: 3}}\n  m_Name: Boats\n  version: 2\n  boats:\n  - id: skiff\n    speed: {speed}\n    prefab: {{fileID: 100100000, guid: {prefab}, type: 3}}\n    upgrades:\n    - cost: 150\n{extra}"
            )
        };
        let repo = TestRepo::init();
        repo.write("Assets/BoatDatabase.cs", "class BoatDatabase {}")
            .write("Assets/BoatDatabase.cs.meta", &format!("guid: {script}\n"))
            .write("Assets/Skiff.prefab", "")
            .write("Assets/Skiff.prefab.meta", &format!("guid: {prefab}\n"))
            .write("Assets/Boats.asset", &asset("12", ""))
            .write("Data/stats.csv", "id,speed\nskiff,12\n")
            .commit_all("one");
        repo.write(
            "Assets/Boats.asset",
            &asset(
                "13.5",
                "  - id: tug\n    speed: 7\n    prefab: {fileID: 0}\n",
            ),
        )
        .write("Data/stats.csv", "id,speed\nskiff,14\n")
        .write("Data/new.csv", "a\n1\n");
        let r = crate::repo::open(repo.path()).unwrap();
        let d = r
            .data_tables(
                None,
                "Assets/Boats.asset",
                Some(&Version::Head),
                &Version::Worktree,
            )
            .unwrap();
        assert_eq!(d.kind, "ScriptableObject · BoatDatabase");
        assert_eq!(d.tables[0].name, "fields");
        assert_eq!(d.tables[0].rows.len(), 2, "m_Name and version");
        let boats = &d.tables[1];
        assert_eq!(boats.columns, ["id", "speed", "prefab", "upgrades[0].cost"]);
        assert_eq!(boats.key.as_deref(), Some("id"));
        assert_eq!(
            boats.rows[0].cells[1],
            [Some("12".into()), Some("13.5".into())]
        );
        assert_eq!(boats.rows[0].cells[2][1].as_deref(), Some("Skiff.prefab"));
        assert_eq!(boats.rows[1].cells[2][1].as_deref(), Some("none"));
        assert_eq!((boats.changed, boats.added), (1, 1));

        let csv = r
            .data_tables(
                None,
                "Data/stats.csv",
                Some(&Version::Head),
                &Version::Worktree,
            )
            .unwrap();
        assert_eq!(csv.kind, "CSV");
        assert_eq!(csv.tables[0].changed_cells, 1);
        let added = r
            .data_tables(
                None,
                "Data/new.csv",
                Some(&Version::Head),
                &Version::Worktree,
            )
            .unwrap();
        assert_eq!(added.tables[0].added, 0, "a new file compares as itself");
        repo.write(
            "Assets/HUD.spriteatlas",
            &format!(
                "--- !u!687078895 &4343727234628468602\nSpriteAtlas:\n  m_Name: HUD\n  m_EditorData:\n    packingSettings:\n      padding: 4\n    packables:\n    - {{fileID: 100100000, guid: {prefab}, type: 3}}\n  m_PackedSprites:\n  - {{fileID: 21300000, guid: {prefab}, type: 3}}\n"
            ),
        );
        let a = r
            .data_tables(None, "Assets/HUD.spriteatlas", None, &Version::Worktree)
            .unwrap();
        assert_eq!(a.kind, "Sprite Atlas");
        let names: Vec<_> = a.tables.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["fields", "packables"]);
        assert_eq!(a.tables[1].columns, ["asset"]);
        assert_eq!(
            a.tables[1].rows[0].cells[0][1].as_deref(),
            Some("Skiff.prefab")
        );
        assert!(
            a.tables[0]
                .rows
                .iter()
                .any(|r| r.cells[0][1].as_deref() == Some("packingSettings.padding"))
        );
        repo.write(
            "Assets/Hull.asset",
            "--- !u!43 &4300000\nMesh:\n  m_Name: Hull\n",
        );
        let err = r
            .data_tables(None, "Assets/Hull.asset", None, &Version::Worktree)
            .unwrap_err();
        assert!(err.to_string().contains("isn't a ScriptableObject"));
    }

    #[test]
    fn finds_prefabs_that_play_a_clip_through_their_controller() {
        let (clip, ctrl) = (
            "a0000000000000000000000000000001",
            "c0000000000000000000000000000002",
        );
        let repo = TestRepo::init();
        repo.write(
            "Assets/Bob.anim",
            "--- !u!74 &7400000\nAnimationClip:\n  m_Name: Bob\n",
        )
        .write("Assets/Bob.anim.meta", &format!("guid: {clip}\n"))
        .write(
            "Assets/Boat.controller",
            &format!("m_Motion: {{fileID: 7400000, guid: {clip}, type: 2}}\n"),
        )
        .write("Assets/Boat.controller.meta", &format!("guid: {ctrl}\n"))
        .write(
            "Assets/Skiff.prefab",
            &format!("m_Controller: {{fileID: 9100000, guid: {ctrl}, type: 2}}\n"),
        )
        .write("Assets/Other.prefab", "m_Controller: {fileID: 0}\n")
        .commit_all("one");
        let r = crate::repo::open(repo.path()).unwrap();
        let git = GitCli::new(&crate::git::locate().unwrap());
        assert_eq!(
            r.clip_users(&git, "Assets/Bob.anim", &Version::Head)
                .unwrap(),
            ["Assets/Skiff.prefab"]
        );
        let c = r
            .clip_curves(
                None,
                "Assets/Bob.anim",
                Some(&Version::Head),
                &Version::Worktree,
            )
            .unwrap();
        assert_eq!((c.name.as_str(), c.keys_before), ("Bob", Some(0)));
        assert_eq!(c.before_error, None);

        repo.write("Assets/Bob.anim", "not a clip\n")
            .commit_all("broken");
        repo.write(
            "Assets/Bob.anim",
            "--- !u!74 &7400000\nAnimationClip:\n  m_Name: Bob\n",
        );
        let c = r
            .clip_curves(
                None,
                "Assets/Bob.anim",
                Some(&Version::Head),
                &Version::Worktree,
            )
            .unwrap();
        assert_eq!((c.name.as_str(), c.keys_before), ("Bob", None));
        assert!(
            c.before_error
                .is_some_and(|e| e.contains("isn't an animation clip")),
            "the earlier version's failure is reported, not hidden"
        );
    }

    #[test]
    fn finds_the_prefabs_and_models_that_use_a_material() {
        let guid = "3333cccc000000000000000000000000";
        let uses = format!("m_Materials:\n  - {{fileID: 2100000, guid: {guid}, type: 2}}\n");
        let repo = TestRepo::init();
        repo.write(
            "Assets/hull.mat",
            "--- !u!21 &2100000\nMaterial:\n  m_Name: Hull\n",
        )
        .write("Assets/hull.mat.meta", &format!("guid: {guid}\n"))
        .write("Assets/Boats/Tug.prefab", &uses)
        .write("Assets/Other.prefab", "m_Materials: []\n")
        .write("Assets/Art/boat.fbx", "fbx")
        .write(
            "Assets/Art/boat.fbx.meta",
            &format!("externalObjects:\n  second: {{fileID: 2100000, guid: {guid}, type: 2}}\n"),
        )
        .commit_all("one");
        repo.write("Assets/Barge.prefab", &uses);
        repo.git(&["add", "Assets/Barge.prefab"]);
        let head = repo.git(&["rev-parse", "HEAD"]).trim().to_owned();
        let r = crate::repo::open(repo.path()).unwrap();
        let git = GitCli::new(&crate::git::locate().unwrap());
        let users = |v: Version| r.material_users(&git, "Assets/hull.mat", &v).unwrap();
        assert_eq!(
            users(Version::Head),
            ["Assets/Boats/Tug.prefab", "Assets/Art/boat.fbx"]
        );
        assert_eq!(users(Version::Commit(head.clone())), users(Version::Head));
        assert_eq!(
            users(Version::Worktree),
            [
                "Assets/Barge.prefab",
                "Assets/Boats/Tug.prefab",
                "Assets/Art/boat.fbx"
            ]
        );
        assert_eq!(users(Version::Index), users(Version::Worktree));
        assert!(
            r.material_users(&git, "Assets/none.mat", &Version::Head)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn serves_versions_and_reads_remaps() {
        let mat_guid = "3333cccc000000000000000000000000";
        let repo = TestRepo::init();
        repo.write("ProjectSettings/ProjectVersion.txt", "m_EditorVersion: 6000.0.1f1\n")
            .write("Assets/boat.fbx", "one")
            .write(
                "Assets/boat.fbx.meta",
                &format!("guid: 4444dddd000000000000000000000000\nModelImporter:\n  externalObjects:\n  - first:\n      type: UnityEngine:Material\n      assembly: UnityEngine.CoreModule\n      name: HullMat\n    second: {{fileID: 2100000, guid: {mat_guid}, type: 2}}\n  - first:\n      type: UnityEngine:Material\n      assembly: UnityEngine.CoreModule\n      name: Lost\n    second: {{fileID: 2100000, guid: 5555eeee000000000000000000000000, type: 2}}\n  meshes:\n    globalScale: 2\n"),
            )
            .write("Assets/hull.mat", "--- !u!21 &2100000\nMaterial:\n  m_Name: Hull\n  m_Shader: {fileID: 46, guid: 0000000000000000f000000000000000, type: 0}\n")
            .write("Assets/hull.mat.meta", &format!("guid: {mat_guid}\n"))
            .commit_all("one");
        repo.write("Assets/boat.fbx", "two");
        let r = crate::repo::open(repo.path()).unwrap();

        assert_eq!(
            r.model_bytes(None, "Assets/boat.fbx", &Version::Head, 0)
                .unwrap(),
            b"one"
        );
        assert_eq!(
            r.model_bytes(None, "Assets/boat.fbx", &Version::Worktree, 0)
                .unwrap(),
            b"two"
        );
        assert!(matches!(
            r.model_bytes(None, "Assets/hull.mat", &Version::Head, 0),
            Err(Error::Refused(_))
        ));

        let info = r
            .model_info(None, "Assets/boat.fbx", &Version::Head)
            .unwrap();
        assert_eq!(info.kind, ModelKind::Fbx);
        assert_eq!(info.scale, 2.0);
        assert_eq!(info.materials[info.remaps["HullMat"]].name, "Hull");
        assert_eq!(info.materials[info.remaps["HullMat"]].shader, "Standard");
        assert!(info.materials[info.remaps["Lost"]].missing);
        assert_eq!(
            r.model_reference("Assets/boat.fbx", "D:/art/hull.mat", &Version::Head)
                .unwrap()
                .as_deref(),
            Some("Assets/hull.mat")
        );
    }
}
