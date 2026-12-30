use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use gitgud_git::repo::Repo;

/// How much the preview cache keeps on disk; past it, the least recently used files go.
pub const BUDGET: u64 = 1024 * 1024 * 1024;

/// Bumped whenever what is kept changes shape or meaning, so older files aren't read.
const FORMAT: u32 = 5;

/// Slow 3D preview results kept on disk across restarts, in `.git/gitgud/cache`:
/// scene and prefab infos at commits (a commit never changes) and shrunk textures
/// (by content). Keys include the app version, so a new build never reads an old
/// builder's results.
pub struct DiskCache {
    root: PathBuf,
}

#[derive(Serialize)]
struct StoredRef<'a, T: Serialize + ?Sized> {
    tree: &'a str,
    path: &'a str,
    info: &'a T,
}

#[derive(Deserialize)]
struct Stored<T> {
    tree: String,
    path: String,
    info: T,
}

/// What the cache holds, for Settings › Caches.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct DiskStats {
    pub models: usize,
    pub textures: usize,
    pub geometry: usize,
    pub bytes: u64,
}

impl DiskCache {
    pub fn new(repo: &Repo) -> Self {
        Self {
            root: repo.git_dir().join("gitgud").join("cache"),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn models(&self) -> PathBuf {
        self.root.join("models")
    }

    fn textures(&self) -> PathBuf {
        self.root.join("textures")
    }

    fn model_file(&self, tree: &str, path: &str) -> PathBuf {
        let key = xxhash_rust::xxh64::xxh64(
            format!("{}\0{FORMAT}\0{tree}\0{path}", gitgud_git::APP_VERSION).as_bytes(),
            0,
        );
        self.models().join(format!("{key:016x}.json"))
    }

    fn geometry_dir(&self) -> PathBuf {
        self.root.join("geometry")
    }

    fn geometry_file(&self, key: &str) -> PathBuf {
        let hash = xxhash_rust::xxh64::xxh64(
            format!("{}\0{FORMAT}\0{key}", gitgud_git::APP_VERSION).as_bytes(),
            0,
        );
        self.geometry_dir().join(format!("{hash:016x}.geo"))
    }

    /// A model file's meshes as the viewer parsed and packed them, by the key it gave
    /// (the file's content, its kind and the parser's version).
    pub fn geometry(&self, key: &str) -> Option<Vec<u8>> {
        read(&self.geometry_file(key))
    }

    pub fn put_geometry(&self, key: &str, bytes: &[u8]) {
        write(&self.geometry_file(key), bytes);
    }

    fn texture_file(&self, key: u64) -> PathBuf {
        self.textures().join(format!(
            "{}-{FORMAT}-{key:016x}.tex",
            gitgud_git::APP_VERSION
        ))
    }

    /// The info of the model `path` in commit tree `tree`, when it was kept.
    pub fn model_info<T: DeserializeOwned>(&self, tree: &str, path: &str) -> Option<T> {
        let file = self.model_file(tree, path);
        let bytes = read(&file)?;
        match serde_json::from_slice::<Stored<T>>(&bytes) {
            Ok(s) if s.tree == tree && s.path == path => Some(s.info),
            Ok(_) => None,
            Err(e) => {
                eprintln!("gitgud: unreadable cache file {}: {e}", file.display());
                let _ = fs::remove_file(&file);
                None
            }
        }
    }

    pub fn put_model_info<T: Serialize + ?Sized>(&self, tree: &str, path: &str, info: &T) {
        match serde_json::to_vec(&StoredRef { tree, path, info }) {
            Ok(bytes) => write(&self.model_file(tree, path), &bytes),
            Err(e) => eprintln!("gitgud: cannot cache the model info of {path}: {e}"),
        }
    }

    /// A prepared texture (shrunk PNG or compressed DDS) by its key: `Some(None)` when
    /// it was found to be best used as is.
    pub fn texture(&self, key: u64) -> Option<Option<Vec<u8>>> {
        read(&self.texture_file(key)).map(|b| (!b.is_empty()).then_some(b))
    }

    pub fn put_texture(&self, key: u64, png: Option<&[u8]>) {
        write(&self.texture_file(key), png.unwrap_or_default());
    }

    pub fn stats(&self) -> DiskStats {
        let mut stats = DiskStats::default();
        for (f, _, size) in files(&self.models()) {
            stats.models += usize::from(f.extension().is_some_and(|e| e == "json"));
            stats.bytes += size;
        }
        for (_, _, size) in files(&self.textures()) {
            stats.textures += 1;
            stats.bytes += size;
        }
        for (_, _, size) in files(&self.geometry_dir()) {
            stats.geometry += 1;
            stats.bytes += size;
        }
        stats
    }

    /// Deletes the least recently used files until the cache fits in `budget` bytes.
    pub fn prune(&self, budget: u64) {
        let mut all = files(&self.models());
        all.extend(files(&self.textures()));
        all.extend(files(&self.geometry_dir()));
        let mut total: u64 = all.iter().map(|f| f.2).sum();
        if total <= budget {
            return;
        }
        all.sort_by_key(|f| f.1);
        for (file, _, size) in all {
            if total <= budget {
                break;
            }
            match fs::remove_file(&file) {
                Ok(()) => total -= size,
                Err(e) if e.kind() == ErrorKind::NotFound => total = total.saturating_sub(size),
                Err(e) => eprintln!("gitgud: cannot delete {}: {e}", file.display()),
            }
        }
    }

    /// Deletes everything the cache holds.
    ///
    /// # Errors
    /// The I/O error when the folder can't be deleted.
    pub fn clear(&self) -> std::io::Result<()> {
        match fs::remove_dir_all(&self.root) {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}

/// Throttle mtime touches on reads so hits don't contend on write handles on Windows.
const TOUCH_INTERVAL: std::time::Duration = std::time::Duration::from_secs(3600);

/// A cached file's bytes; a stale hit counts as a use, so pruning keeps it longer.
fn read(file: &Path) -> Option<Vec<u8>> {
    use std::io::Read;
    let mut handle = match fs::File::open(file) {
        Ok(f) => f,
        Err(e) if e.kind() == ErrorKind::NotFound => return None,
        Err(e) => {
            eprintln!("gitgud: cannot read cache file {}: {e}", file.display());
            return None;
        }
    };
    let modified = handle.metadata().ok().and_then(|m| m.modified().ok());
    let mut bytes = Vec::new();
    if let Err(e) = handle.read_to_end(&mut bytes) {
        eprintln!("gitgud: cannot read cache file {}: {e}", file.display());
        return None;
    }
    drop(handle);
    if modified.is_some_and(|t| t.elapsed().is_ok_and(|age| age > TOUCH_INTERVAL))
        && let Ok(f) = fs::File::options().write(true).open(file)
    {
        let _ = f.set_modified(SystemTime::now());
    }
    Some(bytes)
}

/// Writes through a temporary file, so a concurrent reader never sees half a file.
fn write(file: &Path, bytes: &[u8]) {
    if let Err(e) = gitgud_git::atomic_file::write_atomic(file, bytes, false) {
        eprintln!("gitgud: cannot write cache file {}: {e}", file.display());
    }
}

/// Files in `dir` with their last use and size; none when it doesn't exist. Leaves out a
/// temporary file that may still be written, not one a crash left behind.
fn files(dir: &Path) -> Vec<(PathBuf, SystemTime, u64)> {
    const WRITTEN_WITHIN: std::time::Duration = std::time::Duration::from_secs(3600);
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|e| {
            let m = e.metadata().ok().filter(fs::Metadata::is_file)?;
            let (path, used) = (e.path(), m.modified().unwrap_or(SystemTime::UNIX_EPOCH));
            let being_written = path.extension().is_some_and(|e| e == "tmp")
                && used.elapsed().map_or(true, |age| age < WRITTEN_WITHIN);
            (!being_written).then_some((path, used, m.len()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitgud_git::testing::TestRepo;

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct DummyInfo {
        kind: String,
        key: Option<String>,
        scale: f32,
        from_disk: usize,
    }

    fn info() -> DummyInfo {
        DummyInfo {
            kind: "prefab".into(),
            key: Some("abc".into()),
            scale: 1.0,
            from_disk: 2,
        }
    }

    #[test]
    fn keeps_model_infos_and_textures_until_cleared() {
        let repo = TestRepo::init();
        let r = gitgud_git::repo::open(repo.path()).unwrap();
        let cache = DiskCache::new(&r);
        assert_eq!(cache.stats(), DiskStats::default());
        assert!(cache.model_info::<DummyInfo>("t1", "a.prefab").is_none());

        cache.put_model_info("t1", "a.prefab", &info());
        assert_eq!(
            cache.model_info::<DummyInfo>("t1", "a.prefab"),
            Some(info())
        );
        assert!(
            cache.model_info::<DummyInfo>("t2", "a.prefab").is_none(),
            "another commit"
        );
        assert!(cache.model_info::<DummyInfo>("t1", "b.prefab").is_none());

        assert_eq!(cache.texture(7), None);
        cache.put_texture(7, Some(b"png"));
        cache.put_texture(8, None);
        assert_eq!(cache.texture(7), Some(Some(b"png".to_vec())));
        assert_eq!(cache.texture(8), Some(None), "kept as: use the original");

        let stats = cache.stats();
        assert_eq!((stats.models, stats.textures), (1, 2));
        assert!(stats.bytes > 3);
        cache.clear().unwrap();
        assert_eq!(cache.stats(), DiskStats::default());
        cache.clear().unwrap();
    }

    #[test]
    fn keeps_parsed_geometry_by_its_key() {
        let repo = TestRepo::init();
        let r = gitgud_git::repo::open(repo.path()).unwrap();
        let cache = DiskCache::new(&r);
        assert_eq!(cache.geometry("fbx|blob1|1"), None);
        cache.put_geometry("fbx|blob1|1", b"meshes");
        assert_eq!(cache.geometry("fbx|blob1|1"), Some(b"meshes".to_vec()));
        assert_eq!(cache.geometry("fbx|blob2|1"), None, "other content");
        assert_eq!(cache.geometry("fbx|blob1|2"), None, "another parser");
        let stats = cache.stats();
        assert_eq!(stats.geometry, 1);
        assert_eq!(stats.bytes, 6);
        cache.prune(0);
        assert_eq!(cache.geometry("fbx|blob1|1"), None, "pruned with the rest");
        cache.put_geometry("k", b"x");
        cache.clear().unwrap();
        assert_eq!(cache.stats(), DiskStats::default());
    }

    #[test]
    fn a_file_being_written_is_neither_counted_nor_pruned_and_one_left_behind_is() {
        let repo = TestRepo::init();
        let r = gitgud_git::repo::open(repo.path()).unwrap();
        let cache = DiskCache::new(&r);
        cache.put_texture(1, Some(&[0; 100]));
        let [writing, left] = [2, 3].map(|key| {
            let tmp = cache.texture_file(key).with_extension("tex.1-0.tmp");
            fs::write(&tmp, [0; 10]).unwrap();
            tmp
        });
        fs::File::options()
            .write(true)
            .open(&left)
            .unwrap()
            .set_modified(SystemTime::now() - std::time::Duration::from_secs(2 * 3600))
            .unwrap();
        assert_eq!(cache.stats().bytes, 110);
        cache.prune(100);
        assert!(writing.exists() && !left.exists());
        cache.prune(0);
        assert!(writing.exists());
        assert_eq!(cache.texture(1), None);
    }

    #[test]
    fn prunes_the_least_recently_used_files_first() {
        let repo = TestRepo::init();
        let r = gitgud_git::repo::open(repo.path()).unwrap();
        let cache = DiskCache::new(&r);
        let old = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
        for key in 0..3 {
            cache.put_texture(key, Some(&[0; 100]));
            fs::File::options()
                .write(true)
                .open(cache.texture_file(key))
                .unwrap()
                .set_modified(old + std::time::Duration::from_secs(key))
                .unwrap();
        }
        assert!(cache.texture(0).is_some(), "used just now");
        cache.prune(200);
        assert!(cache.texture(0).is_some());
        assert!(cache.texture(1).is_none(), "the least recently used went");
        assert!(cache.texture(2).is_some());
        assert_eq!(cache.stats().bytes, 200);

        // Fresh hits do not rewrite mtime on every read.
        let fresh = cache.texture_file(2);
        let pinned = SystemTime::now() - std::time::Duration::from_secs(60);
        fs::File::options()
            .write(true)
            .open(&fresh)
            .unwrap()
            .set_modified(pinned)
            .unwrap();
        let before = fs::metadata(&fresh).unwrap().modified().unwrap();
        assert!(cache.texture(2).is_some());
        let after = fs::metadata(&fresh).unwrap().modified().unwrap();
        assert_eq!(before, after, "fresh cache hit should not rewrite mtime");
    }
}
