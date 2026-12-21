use std::collections::{HashMap, VecDeque};
use std::io::Cursor;
use std::path::Path;

use gix::bstr::BStr;
use image::{DynamicImage, ImageEncoder, ImageFormat, ImageReader, RgbaImage};
use image_dds::{ImageFormat as DdsImageFormat, Surface, ddsfile::Dds};
use rayon::prelude::*;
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
    /// Stage 2 of a conflicted path.
    Yours,
    /// Stage 3 of a conflicted path.
    Theirs,
    /// A property merge's result before it's saved, the rest from the index.
    Draft,
}

/// The MIME type of image files the webview can show, by extension.
#[must_use]
pub fn image_type(path: &str) -> Option<&'static str> {
    let ext = Path::new(path).extension()?.to_str()?.to_ascii_lowercase();
    Some(match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "svg" => "image/svg+xml",
        "tga" | "psd" | "dds" | "exr" | "hdr" | "tif" | "tiff" => "image/png",
        _ => return None,
    })
}

/// A prepared texture's place in the memory cache: empty until prepared, then the texture
/// (or `None`: left as is). Locked while it is prepared, so concurrent requests for the
/// same texture (both sides of a compare, a warm-up) wait for one result.
type Slot = std::sync::Arc<std::sync::Mutex<Option<Option<Vec<u8>>>>>;

/// `(repo_key, texture_key)` so clearing one repo's cache leaves other repos warm.
type CacheKey = (u64, u64);

/// Bytes held, insertion order for eviction, and each texture's slot by repo, content hash, size limit and kind.
type ShrunkCache = (usize, VecDeque<CacheKey>, HashMap<CacheKey, Slot>);

/// How many times each texture was actually prepared (not found in a cache), for tests.
#[cfg(test)]
static PREPARED: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<u64, usize>>> =
    std::sync::LazyLock::new(Default::default);

/// Evicts oldest idle slots past [`SHRUNK_BUDGET`] or [`SHRUNK_MAX_ENTRIES`].
static SHRUNK: std::sync::LazyLock<std::sync::Mutex<ShrunkCache>> =
    std::sync::LazyLock::new(Default::default);
const SHRUNK_BUDGET: usize = 256 * 1024 * 1024;
const SHRUNK_MAX_ENTRIES: usize = 2048;

/// A texture for 3D previews.
#[derive(Debug, PartialEq, Eq)]
pub enum PreviewTexture {
    /// GPU-compressed, as DDS.
    Dds(Vec<u8>),
    /// Shrunk, as PNG.
    Png(Vec<u8>),
    /// The image as it is: small enough, or not something to compress or shrink.
    Original(Vec<u8>),
}

static DECODE_GATE: (std::sync::Mutex<usize>, std::sync::Condvar) =
    (std::sync::Mutex::new(0), std::sync::Condvar::new());
static MAX_DECODES: std::sync::OnceLock<usize> = std::sync::OnceLock::new();

/// Limits concurrent heavy image/3D decodes across the protocol and texture warming.
pub struct DecodePermit;

/// Acquires one decode slot, capped at 4–8 based on host parallelism.
#[must_use]
pub fn preview_permit() -> DecodePermit {
    let max = *MAX_DECODES
        .get_or_init(|| std::thread::available_parallelism().map_or(4, |n| n.get().clamp(4, 8)));
    let (count, freed) = &DECODE_GATE;
    let mut running = lock(count);
    while *running >= max {
        running = freed
            .wait(running)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
    }
    *running += 1;
    DecodePermit
}

impl Drop for DecodePermit {
    fn drop(&mut self) {
        let (count, freed) = &DECODE_GATE;
        let mut running = lock(count);
        *running = running.saturating_sub(1);
        freed.notify_one();
    }
}

/// What a 3D preview texture is turned into.
#[derive(Clone, Copy)]
enum Prepared {
    /// Shrunk, as PNG.
    Png,
    /// GPU-compressed, as DDS ([`crate::gpu_texture::bc_dds`]).
    Bc,
    /// Decoded as PNG for formats the webview cannot show directly.
    Shown,
}

fn texture_key_from_hash(content_hash: u64, max: u32, kind: Prepared) -> u64 {
    let mut key_bytes = [0u8; 13];
    key_bytes[..8].copy_from_slice(&content_hash.to_le_bytes());
    key_bytes[8..12].copy_from_slice(&max.to_le_bytes());
    key_bytes[12] = kind as u8;
    xxhash_rust::xxh64::xxh64(&key_bytes, 0)
}

fn repo_cache_key(repo: &Repo) -> u64 {
    let key = crate::paths::folder_key(repo.root());
    xxhash_rust::xxh64::xxh64(key.as_os_str().as_encoded_bytes(), 0)
}

/// The memory cache's slot for `key`, made when there is none.
fn slot(key: CacheKey) -> Slot {
    let mut cache = lock(&SHRUNK);
    if let Some(s) = cache.2.get(&key) {
        return s.clone();
    }
    let s = Slot::default();
    cache.1.push_back(key);
    cache.2.insert(key, s.clone());
    s
}

/// Counts a just-filled slot's texture against the memory budget and evicts oldest idle entries.
fn account(out: Option<&Vec<u8>>) {
    let mut cache = lock(&SHRUNK);
    cache.0 += out.map_or(0, Vec::len);
    let mut checked = cache.1.len();
    while (cache.0 > SHRUNK_BUDGET || cache.2.len() > SHRUNK_MAX_ENTRIES) && checked > 0 {
        checked -= 1;
        let Some(old_key) = cache.1.pop_front() else {
            break;
        };
        let Some(slot) = cache.2.get(&old_key) else {
            continue;
        };
        if std::sync::Arc::strong_count(slot) > 1 {
            cache.1.push_back(old_key);
            continue;
        }
        let evicted_len = {
            match slot.try_lock() {
                Ok(guard) => Some(match guard.as_ref() {
                    Some(Some(bytes)) => bytes.len(),
                    _ => 0,
                }),
                Err(_) => None,
            }
        };
        let Some(evicted_len) = evicted_len else {
            cache.1.push_back(old_key);
            continue;
        };
        cache.0 = cache.0.saturating_sub(evicted_len);
        cache.2.remove(&old_key);
    }
}

/// Removes an empty slot after a failed load so future calls retry cleanly.
fn drop_empty_slot(key: CacheKey, slot: &Slot) {
    let mut cache = lock(&SHRUNK);
    if cache
        .2
        .get(&key)
        .is_some_and(|existing| std::sync::Arc::ptr_eq(existing, slot))
    {
        cache.2.remove(&key);
        cache.1.retain(|&k| k != key);
    }
}

struct EmptySlotGuard<'a> {
    key: CacheKey,
    slot: &'a Slot,
    filled: bool,
}

impl Drop for EmptySlotGuard<'_> {
    fn drop(&mut self) {
        if !self.filled {
            drop_empty_slot(self.key, self.slot);
        }
    }
}

/// An image read for a 3D preview: the file's bytes, its LFS object in place, decoded
/// at most once.
struct Texture {
    path: String,
    bytes: Vec<u8>,
    pixels: std::cell::OnceCell<RgbaImage>,
}

impl Texture {
    fn new(path: &str, bytes: Vec<u8>) -> Self {
        Self {
            path: path.to_owned(),
            bytes,
            pixels: std::cell::OnceCell::new(),
        }
    }

    /// Its size, from the header when the format has one the `image` crate reads.
    fn size(&self) -> Result<(u32, u32), Error> {
        if decoded_here(&self.path) {
            return Ok(self.pixels()?.dimensions());
        }
        check_memory_dimensions(&self.bytes).map_err(|e| Error::Read(format!("{}: {e}", self.path)))
    }

    fn pixels(&self) -> Result<&RgbaImage, Error> {
        if let Some(p) = self.pixels.get() {
            return Ok(p);
        }
        let p = decode_image_rgba(&self.path, &self.bytes)?;
        Ok(self.pixels.get_or_init(|| p))
    }

    /// As the webview shows it: the formats decoded here as PNG, the rest as they are.
    fn to_shown(&self) -> Result<Vec<u8>, Error> {
        if !decoded_here(&self.path) {
            return Ok(self.bytes.clone());
        }
        let p = self.pixels()?;
        encode_rgba_png(p.width(), p.height(), p.as_raw())
            .map_err(|e| Error::Read(format!("{}: invalid PNG ({e})", self.path)))
    }

    fn into_shown(self) -> Result<Vec<u8>, Error> {
        if !decoded_here(&self.path) {
            return Ok(self.bytes);
        }
        let p = match self.pixels.into_inner() {
            Some(p) => p,
            None => decode_image_rgba(&self.path, &self.bytes)?,
        };
        encode_rgba_png(p.width(), p.height(), p.as_raw())
            .map_err(|e| Error::Read(format!("{}: invalid PNG ({e})", self.path)))
    }
}

/// The texture under `key` as `kind`: from the memory cache, else `disk`, else prepared
/// from `texture()`, which only runs then and whose error is returned without keeping
/// anything. The decode and the work after it hold a [`preview_permit`]; reading the
/// file (an LFS download included) doesn't.
fn prepare_keyed<'t>(
    repo_key: u64,
    key: u64,
    max: u32,
    kind: Prepared,
    disk: Option<&crate::disk_cache::DiskCache>,
    texture: &mut dyn FnMut() -> Result<&'t Texture, Error>,
) -> Result<Option<Vec<u8>>, Error> {
    let cache_key = (repo_key, key);
    let slot = slot(cache_key);
    let mut held = lock(&slot);
    if let Some(out) = held.as_ref() {
        return Ok(out.clone());
    }
    let mut guard = EmptySlotGuard {
        key: cache_key,
        slot: &slot,
        filled: false,
    };
    let out = match disk.and_then(|d| d.texture(key)) {
        Some(hit) => hit,
        None => {
            let out = texture().and_then(|texture| {
                let _permit = preview_permit();
                match kind {
                    Prepared::Png => shrink(texture, max),
                    Prepared::Bc => texture.pixels().map(|p| crate::gpu_texture::bc_dds(p, max)),
                    Prepared::Shown => texture.to_shown().map(Some),
                }
            })?;
            #[cfg(test)]
            {
                *PREPARED.lock().unwrap().entry(key).or_default() += 1;
            }
            if let Some(d) = disk {
                d.put_texture(key, out.as_deref());
            }
            out
        }
    };
    account(out.as_ref());
    *held = Some(out.clone());
    guard.filled = true;
    Ok(out)
}

/// Drops shrunk textures kept in memory for `repo` without evicting other repos.
pub(crate) fn forget_shrunk_for(repo: &Repo) {
    let target = repo_cache_key(repo);
    let mut cache = lock(&SHRUNK);
    let keys: Vec<CacheKey> = cache.2.keys().copied().filter(|k| k.0 == target).collect();
    for key in keys {
        if let Some(slot) = cache.2.remove(&key)
            && let Ok(guard) = slot.try_lock()
            && let Some(Some(bytes)) = guard.as_ref()
        {
            cache.0 = cache.0.saturating_sub(bytes.len());
        }
    }
    cache.1.retain(|k| k.0 != target);
}

#[cfg(test)]
pub(crate) fn forget_shrunk() {
    *lock(&SHRUNK) = Default::default();
}

pub(crate) fn check_memory_dimensions(bytes: &[u8]) -> Result<(u32, u32), String> {
    let reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let (w, h) = reader.into_dimensions().map_err(|e| e.to_string())?;
    let pixels = (w as usize).checked_mul(h as usize);
    if w == 0 || h == 0 || pixels.is_none_or(|p| p > MAX_PIXELS) {
        return Err("invalid image dimensions".into());
    }
    Ok((w, h))
}

/// `texture` with its longer side at most `max` px, as fast-compressed PNG, for 3D
/// previews: big textures cost gigabytes and seconds of GPU upload there. `None` when
/// it already fits, read from the header alone where the format allows.
fn shrink(texture: &Texture, max: u32) -> Result<Option<Vec<u8>>, Error> {
    let (w, h) = texture.size()?;
    if max == 0 || w.max(h) <= max {
        return Ok(None);
    }
    let scale = f64::from(max) / f64::from(w.max(h));
    let (sw, sh) = (
        ((f64::from(w) * scale).round() as u32).max(1),
        ((f64::from(h) * scale).round() as u32).max(1),
    );
    let small = image::imageops::thumbnail(texture.pixels()?, sw, sh);
    encode_rgba_png(sw, sh, small.as_raw())
        .map(Some)
        .map_err(|e| Error::Read(format!("{}: invalid PNG ({e})", texture.path)))
}

impl Repo {
    /// Image `path` for 3D previews: GPU-compressed when `bc`, else shrunk to `max`,
    /// else as it is (an SVG always). Kept in memory and on disk under `stored`, the
    /// file as git stores it (its content, or its LFS pointer), so a kept texture is
    /// found without reading an LFS object or decoding. `resolve` turns `stored` into
    /// the file's bytes, only when nothing is kept.
    ///
    /// # Errors
    /// What `resolve` returns, or [`Error::Read`] when the image doesn't decode or is
    /// bigger than 8192 × 8192.
    pub fn preview_texture(
        &self,
        path: &str,
        stored: Vec<u8>,
        max: u32,
        bc: bool,
        resolve: impl FnOnce(Vec<u8>) -> Result<Vec<u8>, Error>,
    ) -> Result<PreviewTexture, Error> {
        if extension(path).as_deref() == Some("svg") {
            return resolve(stored).map(PreviewTexture::Original);
        }
        let disk = crate::disk_cache::DiskCache::new(self);
        let kinds: &[Prepared] = if bc {
            &[Prepared::Bc, Prepared::Png]
        } else {
            &[Prepared::Png]
        };
        let content_hash = xxhash_rust::xxh64::xxh64(&stored, 0);
        let keys: Vec<(Prepared, u64)> = kinds
            .iter()
            .map(|&k| (k, texture_key_from_hash(content_hash, max, k)))
            .collect();
        let wrap = |kind: Prepared, out: Vec<u8>| match kind {
            Prepared::Bc => PreviewTexture::Dds(out),
            Prepared::Png => PreviewTexture::Png(out),
            Prepared::Shown => PreviewTexture::Original(out),
        };
        let texture = std::cell::OnceCell::new();
        let mut state = Some((stored, resolve));
        let mut read = || -> Result<&Texture, Error> {
            if texture.get().is_none() {
                let (stored, run) = state.take().expect("read once");
                let _ = texture.set(Texture::new(path, run(stored)?));
            }
            Ok(texture.get().expect("just read"))
        };
        let repo_key = repo_cache_key(self);
        for &(kind, key) in &keys {
            if let Some(out) = prepare_keyed(repo_key, key, max, kind, Some(&disk), &mut read)? {
                return Ok(wrap(kind, out));
            }
        }
        read()?;
        let texture = texture.into_inner().expect("just read");
        let _permit = preview_permit();
        texture.into_shown().map(PreviewTexture::Original)
    }

    /// The bytes of image `path` at `version`; an LFS pointer is swapped for its
    /// local object.
    ///
    /// # Errors
    /// [`Error::Refused`] when `path` isn't an image, [`Error::NotInVersion`],
    /// [`Error::NotDownloaded`] for its LFS object, or [`Error::Read`].
    pub fn image_bytes(&self, path: &str, version: &Version) -> Result<Vec<u8>, Error> {
        let stored = self.stored_image(path, version)?;
        self.decode_stored_image(path, stored, |s| {
            self.lfs_resolve_with_fetch(None, path, s, 0)
        })
    }

    /// Decodes `stored` image bytes for the webview, caching formats converted to PNG.
    pub(crate) fn decode_stored_image(
        &self,
        path: &str,
        stored: Vec<u8>,
        resolve: impl FnOnce(Vec<u8>) -> Result<Vec<u8>, Error>,
    ) -> Result<Vec<u8>, Error> {
        if !decoded_here(path) {
            return resolve(stored);
        }
        let disk = crate::disk_cache::DiskCache::new(self);
        let key = texture_key_from_hash(xxhash_rust::xxh64::xxh64(&stored, 0), 0, Prepared::Shown);
        let texture = std::cell::OnceCell::new();
        let mut state = Some((stored, resolve));
        let mut read = || -> Result<&Texture, Error> {
            if texture.get().is_none() {
                let (stored, run) = state.take().expect("read once");
                let _ = texture.set(Texture::new(path, run(stored)?));
            }
            Ok(texture.get().expect("just read"))
        };
        Ok(prepare_keyed(
            repo_cache_key(self),
            key,
            0,
            Prepared::Shown,
            Some(&disk),
            &mut read,
        )?
        .expect("Prepared::Shown always returns bytes"))
    }

    pub(crate) fn image_rgba(&self, path: &str, version: &Version) -> Result<RgbaImage, Error> {
        let stored = self.stored_image(path, version)?;
        let resolved = self.lfs_resolve_with_fetch(None, path, stored, 0)?;
        decode_image_rgba(path, &resolved)
    }

    /// Image `path` at `version` as git stores it: its content, or its LFS pointer.
    ///
    /// # Errors
    /// As [`Repo::image_bytes`], short of reading the LFS object.
    pub fn stored_image(&self, path: &str, version: &Version) -> Result<Vec<u8>, Error> {
        if image_type(path).is_none() {
            return Err(Error::Refused(format!("{path} is not an image")));
        }
        if *version == Version::Worktree
            && let Some(pointer) = self.unchanged_lfs_pointer(path)
        {
            return Ok(pointer);
        }
        self.file_at(path, version)
    }

    /// The index's LFS pointer for `path` when the work-tree file is unchanged since it
    /// was staged (git's stat check, racy entries excluded), so the working copy's
    /// texture is kept under the same key as HEAD's.
    fn unchanged_lfs_pointer(&self, path: &str) -> Option<Vec<u8>> {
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
                if !has_negation_ignores(self.root(), ancestors()) {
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
                let [_, yours, theirs] = self.stages(path)?;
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

    pub(crate) fn lfs_resolve_with_fetch(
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

/// Image `path`'s bytes (its LFS object in place) as the webview can show them: TGA,
/// PSD, DDS, EXR, HDR and TIFF decoded to PNG, the rest as they are.
///
/// # Errors
/// [`Error::Read`] when a format decoded here doesn't decode.
pub fn decode_image(path: &str, bytes: Vec<u8>) -> Result<Vec<u8>, Error> {
    Texture::new(path, bytes).into_shown()
}

fn extension(path: &str) -> Option<String> {
    Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
}

/// Whether `path` is a format decoded here, the webview showing none of them.
pub(crate) fn decoded_here(path: &str) -> bool {
    matches!(
        extension(path).as_deref(),
        Some("tga" | "psd" | "dds" | "exr" | "hdr" | "tif" | "tiff")
    )
}

fn decode_image_rgba(path: &str, bytes: &[u8]) -> Result<RgbaImage, Error> {
    let decoded = match extension(path).as_deref() {
        Some("tga") => decode_tga_to_rgba(bytes).map_err(|e| ("TGA", e)),
        Some("psd") => decode_psd_to_rgba(bytes).map_err(|e| ("PSD", e)),
        Some("dds") => decode_dds_to_rgba(bytes).map_err(|e| ("DDS", e)),
        Some("exr") => {
            decode_hdr_format_to_rgba(bytes, ImageFormat::OpenExr).map_err(|e| ("EXR", e))
        }
        Some("hdr") => decode_hdr_format_to_rgba(bytes, ImageFormat::Hdr).map_err(|e| ("HDR", e)),
        Some("tif" | "tiff") => decode_tiff_to_rgba(bytes).map_err(|e| ("TIFF", e)),
        _ => {
            check_memory_dimensions(bytes).map_err(|e| Error::Read(format!("{path}: {e}")))?;
            return image::load_from_memory(bytes)
                .map(DynamicImage::into_rgba8)
                .map_err(|e| Error::Read(format!("{path}: {e}")));
        }
    };
    decoded.map_err(|(kind, e)| Error::Read(format!("{path}: invalid {kind} ({e})")))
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

/// 8192 × 8192, Unity's usual largest texture.
const MAX_PIXELS: usize = 8192 * 8192;

fn decode_tga_to_rgba(data: &[u8]) -> Result<RgbaImage, String> {
    if data.len() < 18 {
        return Err("truncated header".into());
    }
    let id_len = data[0] as usize;
    let color_map_type = data[1];
    let image_type = data[2];
    if color_map_type != 0 {
        return Err("color-mapped TGA is unsupported".into());
    }
    let width = u16::from_le_bytes([data[12], data[13]]) as u32;
    let height = u16::from_le_bytes([data[14], data[15]]) as u32;
    let bpp = data[16];
    let descriptor = data[17];
    if width == 0 || height == 0 || (width as usize) * (height as usize) > MAX_PIXELS {
        return Err("invalid dimensions".into());
    }
    let bytes_per_pixel = match bpp {
        8 => 1usize,
        24 => 3,
        32 => 4,
        _ => return Err(format!("unsupported bit depth {bpp}")),
    };
    let pixel_count = (width as usize) * (height as usize);
    // RLE packs at most 128 pixels per packet: a short file can't hold a big image,
    // so it is refused before the pixel buffer is allocated.
    if pixel_count > data.len().saturating_mul(128) {
        return Err("truncated: too little data for its dimensions".into());
    }
    let mut offset = 18 + id_len;
    if offset > data.len() {
        return Err("truncated pixel offset".into());
    }

    let rle = matches!(image_type, 10 | 11);
    let gray = matches!(image_type, 3 | 11);
    if !matches!(image_type, 2 | 3 | 10 | 11)
        || (gray && bytes_per_pixel != 1)
        || (!gray && bytes_per_pixel == 1)
    {
        return Err(format!("unsupported TGA image type {image_type}"));
    }

    let mut raw = Vec::with_capacity(pixel_count * bytes_per_pixel);
    if !rle {
        let need = pixel_count * bytes_per_pixel;
        if offset + need > data.len() {
            return Err("truncated uncompressed pixel data".into());
        }
        raw.extend_from_slice(&data[offset..offset + need]);
    } else {
        while raw.len() < pixel_count * bytes_per_pixel {
            if offset >= data.len() {
                return Err("truncated RLE packet".into());
            }
            let packet = data[offset];
            offset += 1;
            let count = ((packet & 0x7f) as usize) + 1;
            if packet & 0x80 != 0 {
                if offset + bytes_per_pixel > data.len() {
                    return Err("truncated RLE run pixel".into());
                }
                let px = &data[offset..offset + bytes_per_pixel];
                offset += bytes_per_pixel;
                for _ in 0..count {
                    if raw.len() >= pixel_count * bytes_per_pixel {
                        break;
                    }
                    raw.extend_from_slice(px);
                }
            } else {
                let need = count * bytes_per_pixel;
                if offset + need > data.len() {
                    return Err("truncated RLE raw packet".into());
                }
                let take = need.min(pixel_count * bytes_per_pixel - raw.len());
                raw.extend_from_slice(&data[offset..offset + take]);
                offset += need;
            }
        }
    }

    let top_down = descriptor & 0x20 != 0;
    let right_to_left = descriptor & 0x10 != 0;
    let mut rgba = vec![0u8; pixel_count * 4];
    for y in 0..height as usize {
        let dst_y = if top_down { y } else { height as usize - 1 - y };
        for x in 0..width as usize {
            let dst_x = if right_to_left {
                width as usize - 1 - x
            } else {
                x
            };
            let src_i = (y * width as usize + x) * bytes_per_pixel;
            let dst_i = (dst_y * width as usize + dst_x) * 4;
            match bytes_per_pixel {
                1 => {
                    let g = raw[src_i];
                    rgba[dst_i..dst_i + 4].copy_from_slice(&[g, g, g, 255]);
                }
                3 => {
                    rgba[dst_i..dst_i + 4].copy_from_slice(&[
                        raw[src_i + 2],
                        raw[src_i + 1],
                        raw[src_i],
                        255,
                    ]);
                }
                4 => {
                    rgba[dst_i..dst_i + 4].copy_from_slice(&[
                        raw[src_i + 2],
                        raw[src_i + 1],
                        raw[src_i],
                        raw[src_i + 3],
                    ]);
                }
                _ => {}
            }
        }
    }

    RgbaImage::from_raw(width, height, rgba).ok_or_else(|| "TGA image size overflow".to_owned())
}

fn decode_psd_to_rgba(data: &[u8]) -> Result<RgbaImage, String> {
    if data.len() < 26 || &data[0..4] != b"8BPS" {
        return Err("missing 8BPS header".into());
    }
    let version = u16::from_be_bytes([data[4], data[5]]);
    if version != 1 {
        return Err(format!("unsupported PSD version {version}"));
    }
    let channels = u16::from_be_bytes([data[12], data[13]]) as usize;
    let height = u32::from_be_bytes([data[14], data[15], data[16], data[17]]);
    let width = u32::from_be_bytes([data[18], data[19], data[20], data[21]]);
    let depth = u16::from_be_bytes([data[22], data[23]]);
    let color_mode = u16::from_be_bytes([data[24], data[25]]);
    if !matches!(depth, 8 | 16) || !matches!(color_mode, 1 | 3) || channels == 0 {
        return Err("only 8/16-bit Grayscale/RGB flat PSDs are supported".into());
    }
    if width == 0 || height == 0 || (width as usize) * (height as usize) > MAX_PIXELS {
        return Err("invalid PSD dimensions".into());
    }

    let mut pos = 26usize;
    for _ in 0..3 {
        if pos + 4 > data.len() {
            return Err("truncated section length".into());
        }
        let len =
            u32::from_be_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]) as usize;
        pos = pos
            .checked_add(4 + len)
            .filter(|&p| p <= data.len())
            .ok_or_else(|| "truncated section body".to_owned())?;
    }

    if pos + 2 > data.len() {
        return Err("missing compression method".into());
    }
    let compression = u16::from_be_bytes([data[pos], data[pos + 1]]);
    pos += 2;
    let pixels = (width as usize) * (height as usize);
    // PackBits expands at most 128 times: refuse a short file before allocating planes.
    if pixels > (data.len() - pos).saturating_mul(128) {
        return Err("truncated: too little data for its dimensions".into());
    }
    let sample_bytes = usize::from(depth / 8);
    let row_bytes = (width as usize) * sample_bytes;
    let plane_bytes = pixels * sample_bytes;
    let used_channels = channels.min(4);
    let mut planes = vec![vec![255u8; pixels]; used_channels];

    match compression {
        0 => {
            let need = plane_bytes
                .checked_mul(channels)
                .ok_or_else(|| "PSD channel size overflow".to_owned())?;
            if pos + need > data.len() {
                return Err("truncated raw PSD data".into());
            }
            for (c, plane) in planes.iter_mut().enumerate().take(used_channels) {
                let start = pos + c * plane_bytes;
                if sample_bytes == 1 {
                    plane.copy_from_slice(&data[start..start + pixels]);
                } else {
                    for (i, dst) in plane.iter_mut().enumerate() {
                        *dst = data[start + i * 2];
                    }
                }
            }
        }
        1 => {
            let row_count = channels * (height as usize);
            if pos + row_count * 2 > data.len() {
                return Err("truncated PackBits line table".into());
            }
            let mut line_lens = Vec::with_capacity(row_count);
            for i in 0..row_count {
                let b = pos + i * 2;
                line_lens.push(u16::from_be_bytes([data[b], data[b + 1]]) as usize);
            }
            pos += row_count * 2;
            let mut row_buf = if sample_bytes == 2 {
                vec![0u8; row_bytes]
            } else {
                Vec::new()
            };
            for c in 0..channels {
                for y in 0..height as usize {
                    let len = line_lens[c * height as usize + y];
                    if pos + len > data.len() {
                        return Err("truncated PackBits scanline".into());
                    }
                    let scan = &data[pos..pos + len];
                    pos += len;
                    if c < used_channels {
                        let dst = &mut planes[c][y * width as usize..(y + 1) * width as usize];
                        if sample_bytes == 1 {
                            unpack_bits(scan, dst)?;
                        } else {
                            row_buf.fill(0);
                            unpack_bits(scan, &mut row_buf)?;
                            for (x, px) in dst.iter_mut().enumerate() {
                                *px = row_buf[x * 2];
                            }
                        }
                    }
                }
            }
        }
        other => return Err(format!("unsupported PSD compression {other}")),
    }

    let mut rgba = vec![255u8; pixels * 4];
    let (px_chunks, _) = rgba.as_chunks_mut::<4>();
    for (i, dst) in px_chunks.iter_mut().enumerate() {
        if color_mode == 1 {
            let g = planes[0][i];
            dst[0] = g;
            dst[1] = g;
            dst[2] = g;
            dst[3] = if channels >= 2 { planes[1][i] } else { 255 };
        } else {
            dst[0] = planes[0][i];
            dst[1] = if used_channels >= 2 { planes[1][i] } else { 0 };
            dst[2] = if used_channels >= 3 { planes[2][i] } else { 0 };
            dst[3] = if used_channels >= 4 {
                planes[3][i]
            } else {
                255
            };
        }
    }
    RgbaImage::from_raw(width, height, rgba).ok_or_else(|| "PSD image size overflow".to_owned())
}

fn decode_dds_to_rgba(data: &[u8]) -> Result<RgbaImage, String> {
    let mut cursor = Cursor::new(data);
    let dds = Dds::read(&mut cursor).map_err(|e| e.to_string())?;
    let surface = Surface::from_dds(&dds).map_err(|e| e.to_string())?;
    let pixels = (surface.width as usize).checked_mul(surface.height as usize);
    if surface.width == 0
        || surface.height == 0
        || surface.depth > 1
        || pixels.is_none_or(|p| p > MAX_PIXELS)
    {
        return Err("invalid DDS dimensions".into());
    }
    if is_float_dds_format(surface.image_format) {
        let img = surface
            .decode_layers_mipmaps_rgbaf32(0..1, 0..1)
            .map_err(|e| e.to_string())?
            .into_image()
            .map_err(|e| e.to_string())?;
        let (w, h) = (img.width(), img.height());
        let rgba = tonemap_rgba32f_to_rgba8(img.as_raw());
        RgbaImage::from_raw(w, h, rgba).ok_or_else(|| "DDS image size overflow".to_owned())
    } else {
        surface
            .decode_layers_mipmaps_rgba8(0..1, 0..1)
            .map_err(|e| e.to_string())?
            .into_image()
            .map_err(|e| e.to_string())
    }
}

fn is_float_dds_format(fmt: DdsImageFormat) -> bool {
    matches!(
        fmt,
        DdsImageFormat::R16Float
            | DdsImageFormat::Rg16Float
            | DdsImageFormat::Rgba16Float
            | DdsImageFormat::R32Float
            | DdsImageFormat::Rg32Float
            | DdsImageFormat::Rgb32Float
            | DdsImageFormat::Rgba32Float
            | DdsImageFormat::BC6hRgbUfloat
            | DdsImageFormat::BC6hRgbSfloat
    )
}

fn check_reader_dimensions(data: &[u8], format: ImageFormat) -> Result<(), String> {
    let reader = ImageReader::with_format(Cursor::new(data), format);
    let (w, h) = reader.into_dimensions().map_err(|e| e.to_string())?;
    let pixels = (w as usize).checked_mul(h as usize);
    if w == 0 || h == 0 || pixels.is_none_or(|p| p > MAX_PIXELS) {
        return Err("invalid dimensions".into());
    }
    Ok(())
}

fn decode_hdr_format_to_rgba(data: &[u8], format: ImageFormat) -> Result<RgbaImage, String> {
    check_reader_dimensions(data, format)?;
    let dyn_img = image::load_from_memory_with_format(data, format).map_err(|e| e.to_string())?;
    let rgba32f = dyn_img.into_rgba32f();
    let (w, h) = (rgba32f.width(), rgba32f.height());
    let rgba = tonemap_rgba32f_to_rgba8(rgba32f.as_raw());
    RgbaImage::from_raw(w, h, rgba).ok_or_else(|| "HDR image size overflow".to_owned())
}

fn decode_tiff_to_rgba(data: &[u8]) -> Result<RgbaImage, String> {
    check_reader_dimensions(data, ImageFormat::Tiff)?;
    let dyn_img =
        image::load_from_memory_with_format(data, ImageFormat::Tiff).map_err(|e| e.to_string())?;
    Ok(dyn_img.into_rgba8())
}

fn tonemap_rgba32f_to_rgba8(raw: &[f32]) -> Vec<u8> {
    let mut out = vec![0u8; raw.len()];
    let tonemap_pixel = |px: &[f32; 4], dst: &mut [u8; 4]| {
        for (c, d) in px[..3].iter().zip(&mut dst[..3]) {
            let v = if c.is_finite() && *c > 0.0 { *c } else { 0.0 };
            let mapped = v / (1.0 + v);
            let srgb = mapped.powf(1.0 / 2.2).clamp(0.0, 1.0);
            *d = (srgb * 255.0 + 0.5) as u8;
        }
        let a = if px[3].is_finite() {
            px[3].clamp(0.0, 1.0)
        } else {
            1.0
        };
        dst[3] = (a * 255.0 + 0.5) as u8;
    };
    const PAR_THRESHOLD: usize = 16_384;
    if raw.len() >= PAR_THRESHOLD {
        raw.par_chunks_exact(4096)
            .zip(out.par_chunks_exact_mut(4096))
            .for_each(|(src_chunk, dst_chunk)| {
                for (px, dst) in src_chunk
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(dst_chunk.as_chunks_mut::<4>().0.iter_mut())
                {
                    tonemap_pixel(px, dst);
                }
            });
        let rem = raw.len() % 4096;
        if rem > 0 {
            let start = raw.len() - rem;
            for (px, dst) in raw[start..]
                .as_chunks::<4>()
                .0
                .iter()
                .zip(out[start..].as_chunks_mut::<4>().0.iter_mut())
            {
                tonemap_pixel(px, dst);
            }
        }
    } else {
        for (px, dst) in raw
            .as_chunks::<4>()
            .0
            .iter()
            .zip(out.as_chunks_mut::<4>().0.iter_mut())
        {
            tonemap_pixel(px, dst);
        }
    }
    out
}

fn unpack_bits(src: &[u8], dst: &mut [u8]) -> Result<(), String> {
    let mut si = 0usize;
    let mut di = 0usize;
    while di < dst.len() && si < src.len() {
        let header = src[si] as i8;
        si += 1;
        if header >= 0 {
            let count = (header as usize) + 1;
            if si + count > src.len() {
                return Err("truncated PackBits literal".into());
            }
            let take = count.min(dst.len() - di);
            dst[di..di + take].copy_from_slice(&src[si..si + take]);
            si += count;
            di += take;
        } else if header != -128 {
            let count = ((-i16::from(header)) as usize) + 1;
            if si >= src.len() {
                return Err("truncated PackBits repeat".into());
            }
            let val = src[si];
            si += 1;
            let take = count.min(dst.len() - di);
            dst[di..di + take].fill(val);
            di += take;
        }
    }
    Ok(())
}

/// `rgba` as fast-compressed PNG.
pub(crate) fn encode_rgba_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new_with_quality(
        &mut png,
        image::codecs::png::CompressionType::Fast,
        image::codecs::png::FilterType::Adaptive,
    )
    .write_image(rgba, width, height, image::ExtendedColorType::Rgba8)
    .map_err(|e| e.to_string())?;
    Ok(png)
}

fn has_negation_ignores(root: &Path, ancestors: impl Iterator<Item = String>) -> bool {
    let has_bang = |path: std::path::PathBuf| {
        std::fs::read_to_string(path).is_ok_and(|text| {
            text.lines()
                .any(|line| line.trim_start_matches([' ', '\t']).starts_with('!'))
        })
    };
    if has_bang(root.join(".git/info/exclude")) || has_bang(root.join(".gitignore")) {
        return true;
    }
    ancestors
        .map(|dir| root.join(dir).join(".gitignore"))
        .any(has_bang)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::GenericImageView;

    fn decode_tga_to_png(data: &[u8]) -> Result<Vec<u8>, String> {
        let img = decode_tga_to_rgba(data)?;
        encode_rgba_png(img.width(), img.height(), img.as_raw())
    }

    fn decode_psd_to_png(data: &[u8]) -> Result<Vec<u8>, String> {
        let img = decode_psd_to_rgba(data)?;
        encode_rgba_png(img.width(), img.height(), img.as_raw())
    }

    fn decode_dds_to_png(data: &[u8]) -> Result<Vec<u8>, String> {
        let img = decode_dds_to_rgba(data)?;
        encode_rgba_png(img.width(), img.height(), img.as_raw())
    }

    fn decode_hdr_format_to_png(data: &[u8], format: ImageFormat) -> Result<Vec<u8>, String> {
        let img = decode_hdr_format_to_rgba(data, format)?;
        encode_rgba_png(img.width(), img.height(), img.as_raw())
    }

    fn decode_tiff_to_png(data: &[u8]) -> Result<Vec<u8>, String> {
        let img = decode_tiff_to_rgba(data)?;
        encode_rgba_png(img.width(), img.height(), img.as_raw())
    }

    /// Tests that clear or count the shared texture cache run one at a time: a
    /// clear in one would make another prepare a texture twice.
    fn shared_cache() -> std::sync::MutexGuard<'static, ()> {
        static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
        lock(&ONE)
    }

    fn encoded(img: &image::RgbaImage, format: ImageFormat) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        img.write_to(&mut out, format).unwrap();
        out.into_inner()
    }

    fn tga(w: u16, h: u16) -> Vec<u8> {
        let mut out = vec![0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        out.extend_from_slice(&w.to_le_bytes());
        out.extend_from_slice(&h.to_le_bytes());
        out.extend_from_slice(&[32, 8]);
        out.resize(out.len() + usize::from(w) * usize::from(h) * 4, 200);
        out
    }

    #[test]
    fn shrinks_big_textures_for_3d_and_leaves_small_ones() {
        let shrunk = |path: &str, bytes: Vec<u8>| shrink(&Texture::new(path, bytes), 1024);
        let big = encoded(
            &image::RgbaImage::from_fn(4096, 2048, |x, _| image::Rgba([x as u8, 0, 0, 255])),
            ImageFormat::Png,
        );
        let small = shrunk("a.png", big).unwrap().unwrap();
        let back = image::load_from_memory(&small).unwrap();
        assert_eq!((back.width(), back.height()), (1024, 512));

        let fits = Texture::new(
            "a.png",
            encoded(&image::RgbaImage::new(800, 600), ImageFormat::Png),
        );
        assert_eq!(shrink(&fits, 1024).unwrap(), None, "already small");
        assert!(
            fits.pixels.get().is_none(),
            "its header said so: never decoded"
        );

        let mut jpg = Cursor::new(Vec::new());
        image::RgbImage::new(2000, 10)
            .write_to(&mut jpg, ImageFormat::Jpeg)
            .unwrap();
        assert!(
            shrunk("a.jpg", jpg.into_inner())
                .unwrap()
                .unwrap()
                .starts_with(b"\x89PNG"),
            "JPEG decodes and comes back as PNG"
        );
        let tga = shrunk("t.tga", tga(2048, 8)).unwrap().unwrap();
        let back = image::load_from_memory(&tga).unwrap();
        assert_eq!(
            (back.width(), back.height()),
            (1024, 4),
            "a TGA shrinks from its pixels"
        );
        assert!(shrunk("a.png", b"not an image".to_vec()).is_err());
    }

    #[test]
    fn takes_textures_up_to_8192_square() {
        let header = |w: u16| {
            let mut t = tga(1, 1);
            t.truncate(18);
            t[12..14].copy_from_slice(&w.to_le_bytes());
            t[14..16].copy_from_slice(&8192u16.to_le_bytes());
            decode_tga_to_rgba(&t).unwrap_err()
        };
        assert!(header(8192).starts_with("truncated"), "the size passes");
        assert_eq!(header(8193), "invalid dimensions");
    }

    #[test]
    fn a_texture_that_cant_be_shrunk_is_an_error_not_the_original() {
        let _one = shared_cache();
        let repo = crate::testing::TestRepo::init();
        let r = crate::repo::open(repo.path()).unwrap();
        for bc in [false, true] {
            let got = r.preview_texture("a.png", b"broken".to_vec(), 512, bc, Ok);
            assert!(matches!(got, Err(Error::Read(_))), "{got:?}");
        }
        assert_eq!(
            r.preview_texture("logo.svg", b"<svg/>".to_vec(), 512, true, Ok)
                .unwrap(),
            PreviewTexture::Original(b"<svg/>".to_vec()),
            "an SVG goes as it is"
        );
    }

    #[test]
    fn keeps_shrunk_textures_on_disk() {
        let _one = shared_cache();
        let repo = crate::testing::TestRepo::init();
        let r = crate::repo::open(repo.path()).unwrap();
        let big = encoded(
            &image::RgbaImage::from_fn(2048, 64, |x, y| image::Rgba([x as u8, y as u8, 7, 255])),
            ImageFormat::Png,
        );
        let tiny = encoded(&image::RgbaImage::new(8, 8), ImageFormat::Png);
        let small = r
            .preview_texture("a.png", big.clone(), 512, false, Ok)
            .unwrap();
        assert!(matches!(&small, PreviewTexture::Png(_)));
        assert_eq!(
            r.preview_texture("b.png", tiny.clone(), 512, false, Ok)
                .unwrap(),
            PreviewTexture::Original(tiny)
        );
        let disk = crate::disk_cache::DiskCache::new(&r);
        assert_eq!(
            disk.stats().textures,
            2,
            "the shrunk one and the one left as is"
        );
        forget_shrunk();
        let never = |_| -> Result<Vec<u8>, Error> { panic!("read although it was kept") };
        assert_eq!(
            r.preview_texture("a.png", big, 512, false, never).unwrap(),
            small,
            "read back from disk"
        );
    }

    #[test]
    fn a_kept_preview_texture_is_found_by_the_stored_file_without_decoding() {
        let _one = shared_cache();
        let repo = crate::testing::TestRepo::init();
        let r = crate::repo::open(repo.path()).unwrap();
        let png = |w: u32, seed: u8| {
            encoded(
                &image::RgbaImage::from_fn(w, 32, |x, y| {
                    image::Rgba([x as u8, y as u8, seed, 255])
                }),
                ImageFormat::Png,
            )
        };
        let (big, small) = (png(1500, 3), png(64, 4));
        let stored =
            b"version https://git-lfs.github.com/spec/v1\noid sha256:aa\nsize 9\n".to_vec();
        let never = |_| -> Result<Vec<u8>, Error> { panic!("read although it was kept") };
        let texture =
            |stored: &[u8], bc: bool, read: &dyn Fn(Vec<u8>) -> Result<Vec<u8>, Error>| {
                r.preview_texture("t.png", stored.to_vec(), 512, bc, read)
                    .unwrap()
            };

        let shrunk = texture(&stored, false, &|_| Ok(big.clone()));
        assert!(matches!(&shrunk, PreviewTexture::Png(p) if p.starts_with(b"\x89PNG")));
        assert_eq!(texture(&stored, false, &never), shrunk);
        forget_shrunk();
        assert_eq!(texture(&stored, false, &never), shrunk, "from disk");

        let dds = texture(b"other pointer", true, &|_| Ok(big.clone()));
        assert!(matches!(dds, PreviewTexture::Dds(_)));
        forget_shrunk();
        assert_eq!(texture(b"other pointer", true, &never), dds);

        assert_eq!(
            texture(b"small one", false, &|_| Ok(small.clone())),
            PreviewTexture::Original(small.clone()),
            "small enough: the image as it is"
        );
        let tga = r
            .preview_texture("t.tga", b"tga pointer".to_vec(), 512, false, |_| {
                Ok(tga(16, 4))
            })
            .unwrap();
        assert!(
            matches!(&tga, PreviewTexture::Original(p) if p.starts_with(b"\x89PNG")),
            "a small TGA comes as PNG"
        );
    }

    #[test]
    fn prepares_a_texture_once_for_concurrent_requests() {
        let _one = shared_cache();
        let repo = crate::testing::TestRepo::init();
        let r = crate::repo::open(repo.path()).unwrap();
        let png = encoded(
            &image::RgbaImage::from_fn(1500, 40, |x, y| image::Rgba([x as u8, y as u8, 99, 255])),
            ImageFormat::Png,
        );
        let outs: Vec<_> = std::thread::scope(|s| {
            let handles: Vec<_> = (0..8)
                .map(|_| {
                    s.spawn(|| {
                        r.preview_texture("a.png", png.clone(), 512, true, Ok)
                            .unwrap()
                    })
                })
                .collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });
        assert!(matches!(outs[0], PreviewTexture::Dds(_)));
        assert!(outs.iter().all(|o| *o == outs[0]));
        let key = texture_key_from_hash(xxhash_rust::xxh64::xxh64(&png, 0), 512, Prepared::Bc);
        let prepared = PREPARED.lock().unwrap().get(&key).copied();
        assert_eq!(prepared, Some(1));
    }

    #[test]
    fn image_types_by_extension() {
        assert_eq!(image_type("a/b.PNG"), Some("image/png"));
        assert_eq!(image_type("t.jpeg"), Some("image/jpeg"));
        assert_eq!(image_type("diffuse.tga"), Some("image/png"));
        assert_eq!(image_type("layer.psd"), Some("image/png"));
        assert_eq!(image_type("albedo.dds"), Some("image/png"));
        assert_eq!(image_type("lightmap.exr"), Some("image/png"));
        assert_eq!(image_type("sky.hdr"), Some("image/png"));
        assert_eq!(image_type("mask.tif"), Some("image/png"));
        assert_eq!(image_type("mask.tiff"), Some("image/png"));
        assert_eq!(image_type("Ship.prefab"), None);
        assert_eq!(image_type("noext"), None);
    }

    #[test]
    fn a_tiny_file_claiming_a_big_image_is_refused_before_allocating() {
        let mut tga = vec![0u8; 26];
        tga[2] = 10;
        tga[12..14].copy_from_slice(&4096u16.to_le_bytes());
        tga[14..16].copy_from_slice(&4096u16.to_le_bytes());
        tga[16] = 32;
        assert!(
            decode_tga_to_png(&tga)
                .unwrap_err()
                .contains("too little data")
        );

        let mut psd = b"8BPS".to_vec();
        psd.extend_from_slice(&1u16.to_be_bytes());
        psd.extend_from_slice(&[0u8; 6]);
        psd.extend_from_slice(&4u16.to_be_bytes());
        psd.extend_from_slice(&4096u32.to_be_bytes());
        psd.extend_from_slice(&4096u32.to_be_bytes());
        psd.extend_from_slice(&8u16.to_be_bytes());
        psd.extend_from_slice(&3u16.to_be_bytes());
        psd.extend_from_slice(&[0u8; 12]);
        psd.extend_from_slice(&1u16.to_be_bytes());
        assert!(
            decode_psd_to_png(&psd)
                .unwrap_err()
                .contains("too little data")
        );
    }

    #[test]
    fn tga_and_psd_decode_to_valid_png() {
        let mut tga = vec![0u8; 18 + 8];
        tga[2] = 2;
        tga[12..14].copy_from_slice(&2u16.to_le_bytes());
        tga[14..16].copy_from_slice(&1u16.to_le_bytes());
        tga[16] = 32;
        tga[17] = 0x20;
        tga[18..22].copy_from_slice(&[0, 0, 255, 255]);
        tga[22..26].copy_from_slice(&[255, 0, 0, 128]);
        let png = decode_tga_to_png(&tga).unwrap();
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));

        let mut psd = Vec::new();
        psd.extend_from_slice(b"8BPS");
        psd.extend_from_slice(&1u16.to_be_bytes());
        psd.extend_from_slice(&[0u8; 6]);
        psd.extend_from_slice(&3u16.to_be_bytes());
        psd.extend_from_slice(&1u32.to_be_bytes());
        psd.extend_from_slice(&2u32.to_be_bytes());
        psd.extend_from_slice(&8u16.to_be_bytes());
        psd.extend_from_slice(&3u16.to_be_bytes());
        psd.extend_from_slice(&0u32.to_be_bytes());
        psd.extend_from_slice(&0u32.to_be_bytes());
        psd.extend_from_slice(&0u32.to_be_bytes());
        psd.extend_from_slice(&0u16.to_be_bytes());
        psd.extend_from_slice(&[255, 0, 0, 255, 0, 0]);
        let psd_png = decode_psd_to_png(&psd).unwrap();
        assert!(psd_png.starts_with(b"\x89PNG\r\n\x1a\n"));

        // 16-bit raw RGB PSD (big-endian u16 samples)
        let mut psd16 = Vec::new();
        psd16.extend_from_slice(b"8BPS");
        psd16.extend_from_slice(&1u16.to_be_bytes());
        psd16.extend_from_slice(&[0u8; 6]);
        psd16.extend_from_slice(&3u16.to_be_bytes());
        psd16.extend_from_slice(&1u32.to_be_bytes());
        psd16.extend_from_slice(&2u32.to_be_bytes());
        psd16.extend_from_slice(&16u16.to_be_bytes());
        psd16.extend_from_slice(&3u16.to_be_bytes());
        psd16.extend_from_slice(&0u32.to_be_bytes());
        psd16.extend_from_slice(&0u32.to_be_bytes());
        psd16.extend_from_slice(&0u32.to_be_bytes());
        psd16.extend_from_slice(&0u16.to_be_bytes());
        psd16.extend_from_slice(&[
            200, 1, 10, 2, // R channel
            40, 3, 220, 4, // G channel
            15, 5, 30, 6, // B channel
        ]);
        let psd16_png = decode_psd_to_png(&psd16).unwrap();
        let decoded16 = image::load_from_memory(&psd16_png).unwrap().to_rgba8();
        assert_eq!(decoded16.dimensions(), (2, 1));
        assert_eq!(decoded16.get_pixel(0, 0).0, [200, 40, 15, 255]);
        assert_eq!(decoded16.get_pixel(1, 0).0, [10, 220, 30, 255]);

        // 16-bit PackBits RGB PSD (1x1 repeated byte 0x80 => 128 on each channel)
        let mut psd16_rle = Vec::new();
        psd16_rle.extend_from_slice(b"8BPS");
        psd16_rle.extend_from_slice(&1u16.to_be_bytes());
        psd16_rle.extend_from_slice(&[0u8; 6]);
        psd16_rle.extend_from_slice(&3u16.to_be_bytes());
        psd16_rle.extend_from_slice(&1u32.to_be_bytes());
        psd16_rle.extend_from_slice(&1u32.to_be_bytes());
        psd16_rle.extend_from_slice(&16u16.to_be_bytes());
        psd16_rle.extend_from_slice(&3u16.to_be_bytes());
        psd16_rle.extend_from_slice(&0u32.to_be_bytes());
        psd16_rle.extend_from_slice(&0u32.to_be_bytes());
        psd16_rle.extend_from_slice(&0u32.to_be_bytes());
        psd16_rle.extend_from_slice(&1u16.to_be_bytes());
        psd16_rle.extend_from_slice(&[0, 3, 0, 3, 0, 3]); // 2-byte scanline length per channel (literal 2 bytes => header 1 + 2 bytes)
        psd16_rle.extend_from_slice(&[1, 180, 0]);
        psd16_rle.extend_from_slice(&[1, 90, 0]);
        psd16_rle.extend_from_slice(&[1, 45, 0]);
        let psd16_rle_png = decode_psd_to_png(&psd16_rle).unwrap();
        let decoded16_rle = image::load_from_memory(&psd16_rle_png).unwrap().to_rgba8();
        assert_eq!(decoded16_rle.get_pixel(0, 0).0, [180, 90, 45, 255]);
    }

    #[test]
    fn dds_exr_hdr_and_tiff_decode_to_valid_png() {
        // 1) Uncompressed RGBA8 DDS (2x1)
        let mut dds_rgba = Dds::new_dxgi(image_dds::ddsfile::NewDxgiParams {
            height: 1,
            width: 2,
            depth: None,
            format: image_dds::ddsfile::DxgiFormat::R8G8B8A8_UNorm,
            mipmap_levels: None,
            array_layers: None,
            caps2: None,
            is_cubemap: false,
            resource_dimension: image_dds::ddsfile::D3D10ResourceDimension::Texture2D,
            alpha_mode: image_dds::ddsfile::AlphaMode::Straight,
        })
        .unwrap();
        dds_rgba.data = vec![255, 0, 0, 255, 0, 255, 0, 128];
        let mut dds_bytes = Vec::new();
        dds_rgba.write(&mut dds_bytes).unwrap();
        let dds_png = decode_dds_to_png(&dds_bytes).unwrap();
        let decoded_dds = image::load_from_memory(&dds_png).unwrap().to_rgba8();
        assert_eq!(decoded_dds.dimensions(), (2, 1));
        assert_eq!(decoded_dds.get_pixel(0, 0).0, [255, 0, 0, 255]);

        // 2) BC1/DXT1 DDS (4x4, 8-byte block)
        let mut dds_bc1 = Dds::new_dxgi(image_dds::ddsfile::NewDxgiParams {
            height: 4,
            width: 4,
            depth: None,
            format: image_dds::ddsfile::DxgiFormat::BC1_UNorm,
            mipmap_levels: None,
            array_layers: None,
            caps2: None,
            is_cubemap: false,
            resource_dimension: image_dds::ddsfile::D3D10ResourceDimension::Texture2D,
            alpha_mode: image_dds::ddsfile::AlphaMode::Opaque,
        })
        .unwrap();
        dds_bc1.data = vec![0x00, 0xf8, 0x00, 0xf8, 0, 0, 0, 0];
        let mut bc1_bytes = Vec::new();
        dds_bc1.write(&mut bc1_bytes).unwrap();
        let bc1_png = decode_dds_to_png(&bc1_bytes).unwrap();
        assert_eq!(image::load_from_memory(&bc1_png).unwrap().width(), 4);

        // 3) EXR & HDR (float32 RGB/RGBA)
        let hdr_img = image::DynamicImage::ImageRgb32F(image::Rgb32FImage::from_pixel(
            2,
            2,
            image::Rgb([2.0, 1.0, 0.25]),
        ));
        let mut exr_bytes = Vec::new();
        hdr_img
            .write_to(&mut Cursor::new(&mut exr_bytes), ImageFormat::OpenExr)
            .unwrap();
        let exr_png = decode_hdr_format_to_png(&exr_bytes, ImageFormat::OpenExr).unwrap();
        assert_eq!(
            image::load_from_memory(&exr_png).unwrap().dimensions(),
            (2, 2)
        );

        let mut hdr_bytes = Vec::new();
        hdr_img
            .write_to(&mut Cursor::new(&mut hdr_bytes), ImageFormat::Hdr)
            .unwrap();
        let hdr_png = decode_hdr_format_to_png(&hdr_bytes, ImageFormat::Hdr).unwrap();
        assert_eq!(
            image::load_from_memory(&hdr_png).unwrap().dimensions(),
            (2, 2)
        );

        // 4) TIFF
        let tiff_img = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            3,
            2,
            image::Rgba([12, 34, 56, 255]),
        ));
        let mut tiff_bytes = Vec::new();
        tiff_img
            .write_to(&mut Cursor::new(&mut tiff_bytes), ImageFormat::Tiff)
            .unwrap();
        let tiff_png = decode_tiff_to_png(&tiff_bytes).unwrap();
        let decoded_tiff = image::load_from_memory(&tiff_png).unwrap().to_rgba8();
        assert_eq!(decoded_tiff.dimensions(), (3, 2));
        assert_eq!(decoded_tiff.get_pixel(0, 0).0, [12, 34, 56, 255]);
    }

    #[test]
    fn tga_rejects_rgb_8bpp_and_shrunk_rejects_max_zero() {
        let mut tga = vec![0u8; 19];
        tga[2] = 2; // uncompressed true-color
        tga[12] = 1;
        tga[14] = 1;
        tga[16] = 8; // invalid 8bpp for type 2
        assert!(decode_tga_to_rgba(&tga).is_err());

        let img = RgbaImage::from_pixel(4, 4, image::Rgba([1, 2, 3, 255]));
        let png = encode_rgba_png(4, 4, img.as_raw()).unwrap();
        assert!(shrink(&Texture::new("a.png", png), 0).unwrap().is_none());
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

    #[test]
    fn prepare_keyed_recovers_cleanly_after_panic() {
        let _guard = shared_cache();
        forget_shrunk();
        let key = 0xDEAD_BEEF_CAFE_0001u64;
        let panicked = std::panic::catch_unwind(|| {
            let _ = prepare_keyed(0, key, 64, Prepared::Png, None, &mut || {
                panic!("simulated decoder panic")
            });
        });
        assert!(panicked.is_err());

        let img = encoded(&RgbaImage::new(16, 16), ImageFormat::Png);
        let tex = Texture::new("ok.png", img);
        let res = prepare_keyed(0, key, 64, Prepared::Png, None, &mut || Ok(&tex));
        assert!(res.is_ok(), "slot must not stay poisoned after panic");
        forget_shrunk();
    }

    #[test]
    fn decode_stored_image_caches_converted_formats() {
        let _guard = shared_cache();
        forget_shrunk();
        let repo = crate::testing::TestRepo::init();
        let raw_tga = tga(8, 8);
        repo.write("tex.tga", "placeholder").commit_all("one");
        std::fs::write(repo.path().join("tex.tga"), &raw_tga).unwrap();
        let r = crate::repo::open(repo.path()).unwrap();

        let key = texture_key_from_hash(xxhash_rust::xxh64::xxh64(&raw_tga, 0), 0, Prepared::Shown);
        let first = r.image_bytes("tex.tga", &Version::Worktree).unwrap();
        let second = r.image_bytes("tex.tga", &Version::Worktree).unwrap();
        assert_eq!(first, second);
        assert!(first.starts_with(b"\x89PNG"));
        assert_eq!(PREPARED.lock().unwrap().get(&key).copied(), Some(1));
        forget_shrunk();
    }
}
