mod decode;
mod shrunk;

use std::io::Cursor;
use std::path::Path;

pub use image::RgbaImage;
use image::{DynamicImage, ImageEncoder, ImageFormat, ImageReader};

use decode::{
    checked_dimensions, decode_dds_to_rgba, decode_hdr_format_to_rgba, decode_psd_to_rgba,
    decode_tga_to_rgba, decode_tiff_to_rgba,
};
use gitgud_git::paths::extension_lower;
use gitgud_git::repo::{Error, Repo};
use gitgud_git::sync::lock;
pub use gitgud_git::version::Version;
#[cfg(test)]
pub(crate) use shrunk::forget_shrunk;
pub use shrunk::forget_shrunk_for;
use shrunk::{EmptySlotGuard, account, repo_cache_key, slot};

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

/// How many times each texture was actually prepared (not found in a cache), for tests.
#[cfg(test)]
static PREPARED: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<u64, usize>>> =
    std::sync::LazyLock::new(Default::default);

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
        self.to_shown()
    }
}

/// Reads the texture `path` into `kept` on the first call: `stored` turned into the
/// file's bytes by `resolve`.
fn read_once<'t>(
    kept: &'t std::cell::OnceCell<Texture>,
    path: &'t str,
    stored: Vec<u8>,
    resolve: impl FnOnce(Vec<u8>) -> Result<Vec<u8>, Error> + 't,
) -> impl FnMut() -> Result<&'t Texture, Error> {
    let mut unread = Some((stored, resolve));
    move || {
        if let Some((stored, resolve)) = unread.take() {
            let _ = kept.set(Texture::new(path, resolve(stored)?));
        }
        Ok(kept.get().expect("a failed read isn't asked again"))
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
    account(cache_key, &slot, out.as_ref());
    *held = Some(out.clone());
    guard.filled = true;
    Ok(out)
}

fn check_memory_dimensions(bytes: &[u8]) -> Result<(u32, u32), String> {
    let reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    checked_dimensions(reader)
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
    repo: &Repo,
    path: &str,
    stored: Vec<u8>,
    max: u32,
    bc: bool,
    resolve: impl FnOnce(Vec<u8>) -> Result<Vec<u8>, Error>,
) -> Result<PreviewTexture, Error> {
    if extension_lower(path).as_deref() == Some("svg") {
        return resolve(stored).map(PreviewTexture::Original);
    }
    let disk = crate::disk_cache::DiskCache::new(repo);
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
    let mut read = read_once(&texture, path, stored, resolve);
    let repo_key = repo_cache_key(repo);
    for &(kind, key) in &keys {
        if let Some(out) = prepare_keyed(repo_key, key, max, kind, Some(&disk), &mut read)? {
            return Ok(wrap(kind, out));
        }
    }
    if decoded_here(path) {
        let shown_key = texture_key_from_hash(content_hash, 0, Prepared::Shown);
        if let Some(out) = prepare_keyed(
            repo_key,
            shown_key,
            0,
            Prepared::Shown,
            Some(&disk),
            &mut read,
        )? {
            return Ok(PreviewTexture::Original(out));
        }
    }
    read()?;
    drop(read);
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
pub fn image_bytes(repo: &Repo, path: &str, version: &Version) -> Result<Vec<u8>, Error> {
    let stored = stored_image(repo, path, version)?;
    decode_stored_image(repo, path, stored, |s| {
        repo.lfs_resolve_with_fetch(None, path, s, 0)
    })
}

/// Decodes `stored` image bytes for the webview, caching formats converted to PNG.
pub fn decode_stored_image(
    repo: &Repo,
    path: &str,
    stored: Vec<u8>,
    resolve: impl FnOnce(Vec<u8>) -> Result<Vec<u8>, Error>,
) -> Result<Vec<u8>, Error> {
    if !decoded_here(path) {
        return resolve(stored);
    }
    let disk = crate::disk_cache::DiskCache::new(repo);
    let key = texture_key_from_hash(xxhash_rust::xxh64::xxh64(&stored, 0), 0, Prepared::Shown);
    let texture = std::cell::OnceCell::new();
    Ok(prepare_keyed(
        repo_cache_key(repo),
        key,
        0,
        Prepared::Shown,
        Some(&disk),
        &mut read_once(&texture, path, stored, resolve),
    )?
    .expect("Prepared::Shown always returns bytes"))
}

pub fn image_rgba(repo: &Repo, path: &str, version: &Version) -> Result<RgbaImage, Error> {
    let stored = stored_image(repo, path, version)?;
    let resolved = repo.lfs_resolve_with_fetch(None, path, stored, 0)?;
    decode_image_rgba(path, &resolved)
}

/// Image `path` at `version` as git stores it: its content, or its LFS pointer.
///
/// # Errors
/// As [`image_bytes`], short of reading the LFS object.
pub fn stored_image(repo: &Repo, path: &str, version: &Version) -> Result<Vec<u8>, Error> {
    if image_type(path).is_none() {
        return Err(Error::Refused(format!("{path} is not an image")));
    }
    if *version == Version::Worktree
        && let Some(pointer) = repo.unchanged_lfs_pointer(path)
    {
        return Ok(pointer);
    }
    repo.file_at(path, version)
}

/// Whether `path` is a format decoded here, the webview showing none of them.
fn decoded_here(path: &str) -> bool {
    matches!(
        extension_lower(path).as_deref(),
        Some("tga" | "psd" | "dds" | "exr" | "hdr" | "tif" | "tiff")
    )
}

fn decode_image_rgba(path: &str, bytes: &[u8]) -> Result<RgbaImage, Error> {
    let decoded = match extension_lower(path).as_deref() {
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

/// `rgba` as fast-compressed PNG.
pub fn encode_rgba_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use image::GenericImageView;
    use image_dds::ddsfile::Dds;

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
        let repo = gitgud_git::testing::TestRepo::init();
        let r = gitgud_git::repo::open(repo.path()).unwrap();
        for bc in [false, true] {
            let got = preview_texture(&r, "a.png", b"broken".to_vec(), 512, bc, Ok);
            assert!(matches!(got, Err(Error::Read(_))), "{got:?}");
        }
        assert_eq!(
            preview_texture(&r, "logo.svg", b"<svg/>".to_vec(), 512, true, Ok).unwrap(),
            PreviewTexture::Original(b"<svg/>".to_vec()),
            "an SVG goes as it is"
        );
    }

    #[test]
    fn keeps_shrunk_textures_on_disk() {
        let _one = shared_cache();
        let repo = gitgud_git::testing::TestRepo::init();
        let r = gitgud_git::repo::open(repo.path()).unwrap();
        let big = encoded(
            &image::RgbaImage::from_fn(2048, 64, |x, y| image::Rgba([x as u8, y as u8, 7, 255])),
            ImageFormat::Png,
        );
        let tiny = encoded(&image::RgbaImage::new(8, 8), ImageFormat::Png);
        let small = preview_texture(&r, "a.png", big.clone(), 512, false, Ok).unwrap();
        assert!(matches!(&small, PreviewTexture::Png(_)));
        assert_eq!(
            preview_texture(&r, "b.png", tiny.clone(), 512, false, Ok).unwrap(),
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
            preview_texture(&r, "a.png", big, 512, false, never).unwrap(),
            small,
            "read back from disk"
        );
    }

    #[test]
    fn a_kept_preview_texture_is_found_by_the_stored_file_without_decoding() {
        let _one = shared_cache();
        let repo = gitgud_git::testing::TestRepo::init();
        let r = gitgud_git::repo::open(repo.path()).unwrap();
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
                preview_texture(&r, "t.png", stored.to_vec(), 512, bc, read).unwrap()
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
        let small_tga = |read: &dyn Fn(Vec<u8>) -> Result<Vec<u8>, Error>| {
            preview_texture(&r, "t.tga", b"tga pointer".to_vec(), 512, false, read).unwrap()
        };
        let shown = small_tga(&|_| Ok(tga(16, 4)));
        assert!(
            matches!(&shown, PreviewTexture::Original(p) if p.starts_with(b"\x89PNG")),
            "a small TGA comes as PNG"
        );
        assert_eq!(small_tga(&never), shown);
        forget_shrunk();
        assert_eq!(small_tga(&never), shown, "from disk");
    }

    #[test]
    fn prepares_a_texture_once_for_concurrent_requests() {
        let _one = shared_cache();
        let repo = gitgud_git::testing::TestRepo::init();
        let r = gitgud_git::repo::open(repo.path()).unwrap();
        let png = encoded(
            &image::RgbaImage::from_fn(1500, 40, |x, y| image::Rgba([x as u8, y as u8, 99, 255])),
            ImageFormat::Png,
        );
        let outs: Vec<_> = std::thread::scope(|s| {
            let handles: Vec<_> = (0..8)
                .map(|_| {
                    s.spawn(|| preview_texture(&r, "a.png", png.clone(), 512, true, Ok).unwrap())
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

        let psd = |width: u32, lines: &[u8]| {
            let mut psd = b"8BPS".to_vec();
            psd.extend_from_slice(&1u16.to_be_bytes());
            psd.extend_from_slice(&[0u8; 6]);
            psd.extend_from_slice(&4u16.to_be_bytes());
            psd.extend_from_slice(&4096u32.to_be_bytes());
            psd.extend_from_slice(&width.to_be_bytes());
            psd.extend_from_slice(&8u16.to_be_bytes());
            psd.extend_from_slice(&3u16.to_be_bytes());
            psd.extend_from_slice(&[0u8; 12]);
            psd.extend_from_slice(&1u16.to_be_bytes());
            psd.extend_from_slice(lines);
            decode_psd_to_png(&psd).unwrap_err()
        };
        assert!(psd(4096, &[]).contains("too little data"));
        let empty_lines = [0u8; 4 * 4096 * 2];
        assert!(psd(1000, &empty_lines).contains("too little data"));
        let long_lines = [0xffu8; 4 * 4096 * 2];
        assert!(psd(1000, &long_lines).contains("truncated PackBits"));
    }

    #[test]
    fn a_long_strip_within_the_pixel_limit_decodes() {
        let mut tiff = Cursor::new(Vec::new());
        DynamicImage::new_rgb8(10_000, 20)
            .write_to(&mut tiff, ImageFormat::Tiff)
            .unwrap();
        assert!(decode_tiff_to_png(tiff.get_ref()).is_ok());
        let mut hdr = Cursor::new(Vec::new());
        DynamicImage::new_rgb32f(10_000, 20)
            .write_to(&mut hdr, ImageFormat::Hdr)
            .unwrap();
        assert!(decode_hdr_format_to_png(hdr.get_ref(), ImageFormat::Hdr).is_ok());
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
    fn long_strips_decode_while_their_pixels_fit() {
        let strip = image::DynamicImage::ImageRgb32F(image::Rgb32FImage::new(8193, 1));
        let encoded = |img: &image::DynamicImage, format| {
            let mut bytes = Vec::new();
            img.write_to(&mut Cursor::new(&mut bytes), format).unwrap();
            bytes
        };
        for format in [ImageFormat::OpenExr, ImageFormat::Hdr] {
            decode_hdr_format_to_png(&encoded(&strip, format), format).unwrap();
        }
        let strip = image::DynamicImage::ImageRgba8(strip.to_rgba8());
        decode_tiff_to_png(&encoded(&strip, ImageFormat::Tiff)).unwrap();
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
        let repo = gitgud_git::testing::TestRepo::init();
        let raw_tga = tga(8, 8);
        repo.write("tex.tga", "placeholder").commit_all("one");
        std::fs::write(repo.path().join("tex.tga"), &raw_tga).unwrap();
        let r = gitgud_git::repo::open(repo.path()).unwrap();

        let key = texture_key_from_hash(xxhash_rust::xxh64::xxh64(&raw_tga, 0), 0, Prepared::Shown);
        let first = image_bytes(&r, "tex.tga", &Version::Worktree).unwrap();
        let second = image_bytes(&r, "tex.tga", &Version::Worktree).unwrap();
        assert_eq!(first, second);
        assert!(first.starts_with(b"\x89PNG"));
        assert_eq!(PREPARED.lock().unwrap().get(&key).copied(), Some(1));
        forget_shrunk();
    }
}
