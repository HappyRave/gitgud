use std::path::{Path, PathBuf};

use gitgud_git::repo::{Error, Repo, Status, read_err};
use gitgud_git::version::Version;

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

/// `path` at `version` as stored, an LFS pointer swapped for its local object
/// (downloaded first when it is at most `auto_fetch_max_bytes` and `git` is given).
///
/// # Errors
/// [`Error::Refused`] when the file isn't in that version or its LFS object isn't
/// downloaded; [`Error::Read`] otherwise.
pub fn file_bytes(
    repo: &Repo,
    git: Option<&gitgud_git::cli::GitCli>,
    path: &str,
    version: &Version,
    auto_fetch_max_bytes: u64,
) -> Result<Vec<u8>, Error> {
    let bytes = repo.file_at(path, version)?;
    repo.lfs_resolve_with_fetch(git, path, bytes, auto_fetch_max_bytes)
}

/// A name for what the working copy's viewer of `path` shows: it changes when the file
/// or its `.meta` does at HEAD, in the index or on disk, and, for an asset drawn from
/// other files, when HEAD's tree or any changed asset does.
///
/// # Errors
/// [`Error::Refused`] for a path outside the repo; [`Error::Read`] when HEAD or the
/// index can't be read.
pub fn file_stamp(repo: &Repo, path: &str, status: &Status) -> Result<String, Error> {
    use std::fmt::Write;

    let file = asset_of(path);
    gitgud_git::paths::work_tree_path(repo.root(), file)?;
    let gix = repo.gix();
    let head = gix.head_commit().ok();
    let tree = match &head {
        Some(commit) => Some(commit.tree().map_err(read_err)?),
        None => None,
    };
    let index = repo.cached_index()?;
    let mut stamp = String::new();
    let mut add = |path: &str| -> Result<(), Error> {
        let at_head = match &tree {
            Some(tree) => tree.lookup_entry_by_path(path).map_err(read_err)?,
            None => None,
        };
        let staged = index.entry_by_path(path.into()).map(|e| e.id);
        let disk = std::fs::metadata(repo.root().join(path)).ok();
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
pub fn local_file(repo: &Repo, path: &str, version: &Version) -> Result<Option<PathBuf>, Error> {
    let full = gitgud_git::paths::work_tree_path(repo.root(), path)?;
    if matches!(version, Version::Worktree)
        && gitgud_git::worktree::worktree_has_non_pointer(repo.root(), path)
    {
        return Ok(Some(full));
    }
    let stored = repo.file_at(path, version)?;
    Ok(gitgud_git::lfs::parse_lfs_pointer(&stored)
        .filter(|(oid, _)| gitgud_git::lfs::lfs_is_hydrated(repo, oid))
        .map(|(oid, _)| gitgud_git::lfs::lfs_object_path(repo, &oid)))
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
const DRAWN: [&str; 30] = [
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
    "dds",
    "webp",
    "bmp",
    "gif",
    "ico",
    "svg",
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

#[cfg(test)]
mod tests {
    use super::*;
    use gitgud_git::testing::TestRepo;

    #[test]
    fn a_files_stamp_moves_only_with_what_its_viewer_shows() {
        let repo = TestRepo::init();
        repo.write("horn.wav", "one")
            .write("Boat.prefab", "boat")
            .write("wood.png", "wood")
            .write("notes.txt", "notes")
            .commit_all("assets");
        let r = gitgud_git::repo::open(repo.path()).unwrap();
        let stamps = || {
            let status = r.status().unwrap();
            ["horn.wav", "Boat.prefab"].map(|p| file_stamp(&r, p, &status).unwrap())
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
        assert!(file_stamp(&r, "../out.wav", &r.status().unwrap()).is_err());
    }

    #[test]
    fn serves_files_and_refuses_paths_outside_the_work_tree() {
        let repo = TestRepo::init();
        repo.write("Assets/Audio/horn.wav", "RIFF-one")
            .commit_all("one");
        repo.write("Assets/Audio/horn.wav", "RIFF-two");
        let r = gitgud_git::repo::open(repo.path()).unwrap();
        assert_eq!(
            file_bytes(&r, None, "Assets/Audio/horn.wav", &Version::Head, 0).unwrap(),
            b"RIFF-one"
        );
        assert_eq!(file_mime("x/horn.WAV"), "audio/wav");
        assert_eq!(file_mime("a.woff2"), "font/woff2");
        assert_eq!(file_mime("a.unknown"), "application/octet-stream");

        assert!(matches!(
            r.file_at(".git/config", &Version::Worktree),
            Err(Error::Refused(_))
        ));
        assert!(matches!(
            local_file(&r, "../escape", &Version::Worktree),
            Err(Error::Refused(_))
        ));
        assert!(matches!(
            local_file(&r, ".git/config", &Version::Worktree),
            Err(Error::Refused(_))
        ));
    }
}
