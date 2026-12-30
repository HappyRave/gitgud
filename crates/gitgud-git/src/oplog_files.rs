use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

use crate::atomic_file::write_atomic;
use crate::repo::{Error, read_err};

const PACKED: &str = ".zst";
/// zstd's fastest level: an index shrinks 4 to 5 times, and higher levels gain little.
const LEVEL: i32 = 1;

/// The op log's folder: compressed copies of the index and each action's list of
/// files, named by `log.json`. Older logs hold raw copies (`.index`),
/// which still read.
pub(crate) struct OpLogFiles {
    dir: PathBuf,
}

impl OpLogFiles {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    /// Keeps a copy of the index `bytes` and returns its name; identical copies share one file.
    pub fn store_index(&self, bytes: &[u8]) -> Result<String, Error> {
        let hash = xxhash_rust::xxh64::xxh64(bytes, 0);
        let name = format!("idx-{hash:016x}-{}.index{PACKED}", bytes.len());
        self.write(&name, bytes, false)?;
        Ok(name)
    }

    pub fn read_index(&self, name: &str) -> Result<Vec<u8>, Error> {
        match self.read(name)? {
            Some(bytes) => Ok(bytes),
            None => Err(Error::Read(format!(
                "the op log's copy of the index ({name}) is missing"
            ))),
        }
    }

    /// Compresses the raw copy `name`, kept until the log stops naming it, and
    /// returns the compressed copy's name.
    pub fn pack_index(&self, name: &str) -> Result<String, Error> {
        let packed = format!("{name}{PACKED}");
        let bytes = fs::read(self.path(name)).map_err(read_err)?;
        self.write(&packed, &bytes, false)?;
        Ok(packed)
    }

    pub fn write_paths(&self, name: &str, paths: &[String]) -> Result<(), Error> {
        self.write(name, &serde_json::to_vec(paths).map_err(read_err)?, true)
    }

    pub fn read_paths(&self, name: &str) -> Result<Vec<String>, Error> {
        match self.read(name)? {
            Some(json) => serde_json::from_slice(&json).map_err(read_err),
            None => Err(Error::Read(format!(
                "the op log's list of files ({name}) is missing"
            ))),
        }
    }

    /// The size of every file in the folder.
    pub fn sizes(&self) -> HashMap<String, u64> {
        fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let meta = e.metadata().ok().filter(fs::Metadata::is_file)?;
                Some((e.file_name().to_string_lossy().into_owned(), meta.len()))
            })
            .collect()
    }

    pub fn remove(&self, name: &str) {
        let _ = fs::remove_file(self.path(name));
    }

    fn write(&self, name: &str, bytes: &[u8], overwrite: bool) -> Result<(), Error> {
        let path = self.path(name);
        if !overwrite && fs::metadata(&path).is_ok_and(|m| m.len() > 0) {
            return Ok(());
        }
        let packed = zstd::bulk::compress(bytes, LEVEL).map_err(read_err)?;
        write_atomic(&path, &packed, false).map_err(read_err)
    }

    fn read(&self, name: &str) -> Result<Option<Vec<u8>>, Error> {
        let bytes = match fs::read(self.path(name)) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(read_err(e)),
        };
        if !is_packed(name) {
            return Ok(Some(bytes));
        }
        zstd::stream::decode_all(bytes.as_slice())
            .map(Some)
            .map_err(|e| Error::Read(format!("the op log's {name} is damaged: {e}")))
    }
}

pub(crate) fn is_packed(name: &str) -> bool {
    name.ends_with(PACKED)
}

/// The file holding the list of files of the action `id` recorded at `time`.
pub(crate) fn paths_name(id: u64, time: i64) -> String {
    format!("paths-{id}-{time}.json{PACKED}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files() -> (tempfile::TempDir, OpLogFiles) {
        let tmp = tempfile::tempdir().unwrap();
        let files = OpLogFiles::new(tmp.path().join("oplog"));
        (tmp, files)
    }

    #[test]
    fn an_index_comes_back_byte_for_byte_and_identical_ones_share_a_file() {
        let (_tmp, files) = files();
        let bytes = b"DIRC entry ".repeat(1000);

        let name = files.store_index(&bytes).unwrap();

        assert_eq!(files.store_index(&bytes).unwrap(), name);
        assert_eq!(files.sizes().len(), 1);
        assert!(files.sizes()[&name] < bytes.len() as u64 / 10);
        assert_eq!(files.read_index(&name).unwrap(), bytes);
    }

    #[test]
    fn raw_copies_read_and_pack() {
        let (_tmp, files) = files();
        fs::create_dir_all(&files.dir).unwrap();
        fs::write(files.path("7-after.index"), b"DIRC").unwrap();

        assert_eq!(files.read_index("7-after.index").unwrap(), b"DIRC");
        let packed = files.pack_index("7-after.index").unwrap();
        assert_eq!(packed, "7-after.index.zst");
        assert_eq!(files.read_index(&packed).unwrap(), b"DIRC");
    }

    #[test]
    fn missing_and_damaged_files_are_named() {
        let (_tmp, files) = files();
        let name = paths_name(3, 99);
        let err = files.read_paths(&name).unwrap_err().to_string();
        assert!(err.contains(&name) && err.contains("missing"), "{err}");

        fs::create_dir_all(&files.dir).unwrap();
        fs::write(files.path(&name), b"not zstd").unwrap();
        let err = files.read_paths(&name).unwrap_err().to_string();
        assert!(err.contains(&name) && err.contains("damaged"), "{err}");

        files.write_paths(&name, &["a.txt".to_owned()]).unwrap();
        assert_eq!(files.read_paths(&name).unwrap(), vec!["a.txt"]);
    }
}
