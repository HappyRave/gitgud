use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::image::Version;
use crate::repo::{Error, Repo, Status, read_err};

/// The MIME type a file is served with on the `gitgud` protocol's `/file` route.
#[must_use]
pub fn file_mime(path: &str) -> &'static str {
    let ext = Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "wav" => "audio/wav",
        "mp3" => "audio/mpeg",
        "ogg" | "oga" => "audio/ogg",
        "flac" => "audio/flac",
        "aif" | "aiff" => "audio/aiff",
        "m4a" => "audio/mp4",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "pdf" => "application/pdf",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttc" => "font/collection",
        "csv" | "tsv" => "text/csv; charset=utf-8",
        "json" => "application/json",
        _ => "application/octet-stream",
    }
}

impl Repo {
    /// `path` at `version` as stored, an LFS pointer swapped for its local object
    /// (downloaded first when it is at most `auto_fetch_max_bytes` and `git` is given).
    ///
    /// # Errors
    /// [`Error::Refused`] when the file isn't in that version or its LFS object isn't
    /// downloaded; [`Error::Read`] otherwise.
    pub fn file_bytes(
        &self,
        git: Option<&crate::cli::GitCli>,
        path: &str,
        version: &Version,
        auto_fetch_max_bytes: u64,
    ) -> Result<Vec<u8>, Error> {
        let bytes = self.file_at(path, version)?;
        self.lfs_resolve_with_fetch(git, path, bytes, auto_fetch_max_bytes)
    }

    /// Whether a Unity file is stored as text, and the class of its first object.
    ///
    /// # Errors
    /// As [`Repo::file_bytes`].
    pub fn unity_asset_info(&self, path: &str, version: &Version) -> Result<UnityAssetInfo, Error> {
        // A binary asset (TerrainData, hundreds of MB) is told by its head alone; a huge text
        // scene/prefab streams in chunks so it never loads the whole file into memory.
        if let Some(file) = self.local_file(path, version)? {
            use std::io::Read;
            let size = std::fs::metadata(&file).map_err(read_err)?.len();
            let mut reader = std::fs::File::open(&file).map_err(read_err)?;
            let mut head = Vec::with_capacity(HEAD);
            while head.len() < HEAD {
                let mut tmp = [0u8; 8192];
                let want = tmp.len().min(HEAD - head.len());
                match reader.read(&mut tmp[..want]) {
                    Ok(0) => break,
                    Ok(n) => head.extend_from_slice(&tmp[..n]),
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(e) => return Err(read_err(e)),
                }
            }
            if head.contains(&0) {
                return Ok(UnityAssetInfo {
                    binary: true,
                    class_id: None,
                    size,
                    objects: 0,
                });
            }
            let class_id = String::from_utf8_lossy(&head)
                .lines()
                .find_map(crate::unity_yaml::parse_doc_header)
                .map(|(class, _, _)| class);
            let marker = b"\n--- !u!1 &";
            let overlap = marker.len() - 1;
            let finder = memchr::memmem::Finder::new(marker);
            let mut objects =
                u32::from(head.starts_with(&marker[1..])) + finder.find_iter(&head).count() as u32;
            let mut carry = head.len().min(overlap);
            let mut buf = vec![0u8; overlap + HEAD];
            buf[..carry].copy_from_slice(&head[head.len() - carry..]);
            loop {
                let n = match reader.read(&mut buf[carry..]) {
                    Ok(0) => break,
                    Ok(n) => n,
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(e) => return Err(read_err(e)),
                };
                let total = carry + n;
                objects += finder.find_iter(&buf[..total]).count() as u32;
                let keep = total.min(overlap);
                buf.copy_within(total - keep..total, 0);
                carry = keep;
            }
            return Ok(UnityAssetInfo {
                binary: false,
                class_id,
                size,
                objects,
            });
        }
        let bytes = self.file_bytes(None, path, version, 0)?;
        Ok(UnityAssetInfo::read(&bytes))
    }

    /// A name for what the working copy's viewer of `path` shows: it changes when the file
    /// or its `.meta` does at HEAD, in the index or on disk, and, for an asset drawn from
    /// other files, when HEAD's tree or any changed asset does.
    ///
    /// # Errors
    /// [`Error::Refused`] for a path outside the repo; [`Error::Read`] when HEAD or the
    /// index can't be read.
    pub fn file_stamp(&self, path: &str, status: &Status) -> Result<String, Error> {
        use std::fmt::Write;

        let file = asset_of(path);
        crate::worktree::validate_worktree_rel_path(self.root(), file)?;
        let gix = self.gix();
        let head = gix.head_commit().ok();
        let tree = match &head {
            Some(commit) => Some(commit.tree().map_err(read_err)?),
            None => None,
        };
        let index = self.cached_index()?;
        let mut stamp = String::new();
        let mut add = |path: &str| -> Result<(), Error> {
            let at_head = match &tree {
                Some(tree) => tree.lookup_entry_by_path(path).map_err(read_err)?,
                None => None,
            };
            let staged = index.entry_by_path(path.into()).map(|e| e.id);
            let disk = std::fs::metadata(self.root().join(path)).ok();
            let disk = disk.map(|m| (m.len(), m.modified().ok()));
            let at_head = at_head.map(|e| e.object_id());
            let _ = write!(stamp, "{path}:{at_head:?}:{staged:?}:{disk:?};");
            Ok(())
        };
        add(file)?;
        add(&format!("{file}.meta"))?;
        if has_extension(file, &DRAWS_OTHERS) {
            for entry in &status.entries {
                if has_extension(asset_of(&entry.path), &DRAWN) {
                    add(&entry.path)?;
                }
            }
            if let Some(tree) = &tree {
                let _ = write!(stamp, "{}", tree.id);
            }
        }
        Ok(format!(
            "{:016x}",
            xxhash_rust::xxh64::xxh64(stamp.as_bytes(), 0)
        ))
    }

    /// The file on disk holding `path` at `version`, when there is one to read
    /// in part: the work tree's copy (not a pointer), or the downloaded LFS object
    /// the version's pointer names.
    ///
    /// # Errors
    /// As [`Repo::file_at`].
    pub(crate) fn local_file(
        &self,
        path: &str,
        version: &Version,
    ) -> Result<Option<PathBuf>, Error> {
        let full = crate::worktree::validate_worktree_rel_path(self.root(), path)?;
        if matches!(version, Version::Worktree)
            && crate::worktree::worktree_has_non_pointer(self.root(), path)
        {
            return Ok(Some(full));
        }
        let stored = self.file_at(path, version)?;
        Ok(crate::lfs::parse_lfs_pointer(&stored)
            .filter(|(oid, _)| crate::lfs::lfs_is_hydrated(self, oid))
            .map(|(oid, _)| crate::lfs::lfs_object_path(self, &oid)))
    }
}

/// Assets whose viewer also draws the files they refer to.
const DRAWS_OTHERS: [&str; 11] = [
    "unity",
    "prefab",
    "mat",
    "asset",
    "anim",
    "spriteatlas",
    "fbx",
    "obj",
    "gltf",
    "glb",
    "dae",
];
/// Assets those viewers draw.
const DRAWN: [&str; 24] = [
    "prefab",
    "mat",
    "asset",
    "anim",
    "controller",
    "overridecontroller",
    "terrainlayer",
    "shader",
    "shadergraph",
    "fbx",
    "obj",
    "gltf",
    "glb",
    "bin",
    "mtl",
    "png",
    "jpg",
    "jpeg",
    "tga",
    "psd",
    "tif",
    "tiff",
    "exr",
    "hdr",
];

fn asset_of(path: &str) -> &str {
    path.strip_suffix(".meta").unwrap_or(path)
}

fn has_extension(path: &str, extensions: &[&str]) -> bool {
    Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| extensions.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

/// How much of a file [`UnityAssetInfo::read`] looks at to tell text from binary.
const HEAD: usize = 64 * 1024;

/// What a Unity YAML-extension file holds, for picking its viewer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnityAssetInfo {
    /// Stored in Unity's binary format (Asset Serialization isn't Force Text).
    pub binary: bool,
    /// Unity class id of the first object (114 MonoBehaviour, 43 Mesh, 21 Material…).
    pub class_id: Option<u32>,
    pub size: u64,
    /// GameObjects in the file (a scene's or prefab's object count).
    pub objects: u32,
}

impl UnityAssetInfo {
    pub(crate) fn read(bytes: &[u8]) -> Self {
        let head = &bytes[..bytes.len().min(HEAD)];
        let text = String::from_utf8_lossy(head);
        let binary = head.contains(&0);
        let class_id = if binary {
            None
        } else {
            text.lines()
                .find_map(crate::unity_yaml::parse_doc_header)
                .map(|(class, _, _)| class)
        };
        let objects = if binary {
            0
        } else {
            let marker = b"\n--- !u!1 &";
            memchr::memmem::find_iter(bytes, marker).count() as u32
                + u32::from(bytes.starts_with(&marker[1..]))
        };
        Self {
            binary,
            class_id,
            size: bytes.len() as u64,
            objects,
        }
    }
}

/// Where "Open in default app" copies are written for this run of gitgud.
#[must_use]
pub fn open_copies_dir() -> PathBuf {
    std::env::temp_dir()
        .join("gitgud-open")
        .join(std::process::id().to_string())
}

/// Writes `bytes` as a read-only copy named after `path` (with `label` in the name, so
/// two versions can be open at once) and returns where.
///
/// # Errors
/// [`Error::Read`] when the copy can't be written.
pub fn write_open_copy(path: &str, label: &str, bytes: &[u8]) -> Result<PathBuf, Error> {
    let name = Path::new(path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file");
    let (stem, ext) = name.rsplit_once('.').unwrap_or((name, ""));
    let safe: String = label
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let dir = open_copies_dir();
    std::fs::create_dir_all(&dir).map_err(read_err)?;
    let file = dir.join(if ext.is_empty() {
        format!("{stem} ({safe})")
    } else {
        format!("{stem} ({safe}).{ext}")
    });
    // An earlier copy (the same version opened again) is read-only.
    match std::fs::metadata(&file) {
        Ok(old) => {
            let mut perms = old.permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            perms.set_readonly(false);
            std::fs::set_permissions(&file, perms).map_err(read_err)?;
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(read_err(e)),
    }
    std::fs::write(&file, bytes).map_err(read_err)?;
    let mut perms = std::fs::metadata(&file).map_err(read_err)?.permissions();
    perms.set_readonly(true);
    std::fs::set_permissions(&file, perms).map_err(read_err)?;
    Ok(file)
}

/// Deletes this run's copies (when gitgud closes).
pub fn clean_open_copies() {
    remove_copies(&open_copies_dir());
}

/// Deletes copies left by runs that didn't close cleanly: folders untouched for a day,
/// so another gitgud still running keeps its own.
pub fn clean_stale_open_copies() {
    let Ok(entries) = std::fs::read_dir(std::env::temp_dir().join("gitgud-open")) else {
        return;
    };
    let day = std::time::Duration::from_secs(24 * 60 * 60);
    for entry in entries.flatten() {
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > day);
        if old {
            remove_copies(&entry.path());
        }
    }
}

fn remove_copies(dir: &Path) {
    let Ok(files) = std::fs::read_dir(dir) else {
        return;
    };
    for f in files.flatten() {
        if let Ok(meta) = f.metadata() {
            let mut perms = meta.permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            perms.set_readonly(false);
            let _ = std::fs::set_permissions(f.path(), perms);
        }
    }
    if let Err(e) = std::fs::remove_dir_all(dir) {
        eprintln!("gitgud: cannot delete {}: {e}", dir.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TestRepo;

    #[test]
    fn a_big_binary_asset_is_told_by_its_head_with_its_full_size() {
        let repo = TestRepo::init();
        let mut terrain = vec![0u8; 300_000];
        terrain[100] = 7;
        std::fs::write(repo.path().join("Island.asset"), &terrain).unwrap();
        repo.write(
            "Ship.prefab",
            "%YAML 1.1\n--- !u!1 &1\nGameObject:\n--- !u!1 &2\nGameObject:\n",
        )
        .commit_all("assets");
        let r = crate::repo::open(repo.path()).unwrap();
        for version in [Version::Worktree, Version::Head] {
            let info = r.unity_asset_info("Island.asset", &version).unwrap();
            assert_eq!((info.binary, info.size), (true, 300_000), "{version:?}");
            let prefab = r.unity_asset_info("Ship.prefab", &version).unwrap();
            assert_eq!((prefab.binary, prefab.objects), (false, 2), "{version:?}");
        }
    }

    #[test]
    fn a_files_stamp_moves_only_with_what_its_viewer_shows() {
        let repo = TestRepo::init();
        repo.write("horn.wav", "one")
            .write("Boat.prefab", "boat")
            .write("wood.png", "wood")
            .write("notes.txt", "notes")
            .commit_all("assets");
        let r = crate::repo::open(repo.path()).unwrap();
        let stamps = || {
            let status = r.status().unwrap();
            ["horn.wav", "Boat.prefab"].map(|p| r.file_stamp(p, &status).unwrap())
        };
        let [horn, boat] = stamps();

        repo.write("notes.txt", "other notes").git(&["add", "."]);
        assert_eq!(stamps(), [horn.clone(), boat.clone()]);

        repo.write("wood.png", "darker wood");
        let [same_horn, new_boat] = stamps();
        assert_eq!(same_horn, horn);
        assert_ne!(new_boat, boat, "the prefab draws the texture");

        repo.write("horn.wav", "longer");
        let [edited, _] = stamps();
        assert_ne!(edited, horn);
        repo.git(&["add", "horn.wav"]);
        let [staged, _] = stamps();
        assert_ne!(staged, edited);
        repo.write("horn.wav.meta", "import settings");
        assert_ne!(stamps()[0], staged);
        assert!(r.file_stamp("../out.wav", &r.status().unwrap()).is_err());
    }

    #[test]
    fn tells_text_from_binary_unity_files_and_reads_the_class() {
        let so = UnityAssetInfo::read(
            b"%YAML 1.1\n%TAG !u! tag:unity3d.com,2011:\n--- !u!114 &11400000\nMonoBehaviour:\n",
        );
        assert_eq!((so.binary, so.class_id), (false, Some(114)));
        let bin = UnityAssetInfo::read(b"\0\0\0\0\x16\0\0\0unity binary");
        assert_eq!((bin.binary, bin.class_id), (true, None));
        let scene = UnityAssetInfo::read(
            b"--- !u!29 &1\nOcclusionCullingSettings:\n--- !u!1 &5\nGameObject:\n--- !u!4 &6\nTransform:\n--- !u!1 &7\nGameObject:\n--- !u!1001 &8\nPrefabInstance:\n",
        );
        assert_eq!(scene.objects, 2);
        assert_eq!(
            UnityAssetInfo::read(b"--- !u!1 &5\nGameObject:\n").objects,
            1
        );
    }

    #[test]
    fn serves_files_and_writes_open_copies() {
        let repo = TestRepo::init();
        repo.write("Assets/Audio/horn.wav", "RIFF-one")
            .commit_all("one");
        repo.write("Assets/Audio/horn.wav", "RIFF-two");
        let r = crate::repo::open(repo.path()).unwrap();
        assert_eq!(
            r.file_bytes(None, "Assets/Audio/horn.wav", &Version::Head, 0)
                .unwrap(),
            b"RIFF-one"
        );
        assert_eq!(file_mime("x/horn.WAV"), "audio/wav");
        assert_eq!(file_mime("a.woff2"), "font/woff2");
        assert_eq!(file_mime("a.unknown"), "application/octet-stream");

        let copy = write_open_copy("Assets/Audio/horn.wav", "HEAD 1a2b", b"RIFF-one").unwrap();
        assert!(copy.ends_with("horn (HEAD-1a2b).wav"));
        assert_eq!(std::fs::read(&copy).unwrap(), b"RIFF-one");
        assert!(std::fs::metadata(&copy).unwrap().permissions().readonly());
        let again = write_open_copy("Assets/Audio/horn.wav", "HEAD 1a2b", b"RIFF-new").unwrap();
        assert_eq!(again, copy, "opened again: the read-only copy is rewritten");
        assert_eq!(std::fs::read(&copy).unwrap(), b"RIFF-new");
        assert!(matches!(
            r.file_at(".git/config", &Version::Worktree),
            Err(Error::Refused(_))
        ));
        assert!(matches!(
            r.local_file("../escape", &Version::Worktree),
            Err(Error::Refused(_))
        ));
        assert!(matches!(
            r.local_file(".git/config", &Version::Worktree),
            Err(Error::Refused(_))
        ));
        clean_open_copies();
        assert!(!copy.exists());
    }
}
