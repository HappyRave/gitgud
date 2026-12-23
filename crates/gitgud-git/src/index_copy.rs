use std::path::Path;
use std::time::UNIX_EPOCH;

use crate::repo::{Error, read_err};

const HEADER: usize = 12;
const MTIME: usize = 8;
const SIZE: usize = 36;
const OID: usize = 40;
const EXTENDED: u16 = 0x4000;

/// Reads the index at `path` for putting it back later, `None` when there is none.
///
/// git compares file times by the second, and an index newer than an entry vouches for it.
/// A copy put back is newer than all its entries, so those written in the index's own
/// second lose their size, as git itself does for them: their content is compared instead.
///
/// # Errors
/// [`Error::Read`] when it can't be read or isn't an index.
pub(crate) fn read_index_copy(
    path: &Path,
    hash_kind: gix::hash::Kind,
) -> Result<Option<Vec<u8>>, Error> {
    let written = match std::fs::metadata(path) {
        Ok(meta) => meta.modified().map_err(read_err)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(read_err(e)),
    };
    let mut bytes = std::fs::read(path).map_err(read_err)?;
    let written = written
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    forget_sizes(&mut bytes, written, hash_kind)
        .ok_or_else(|| Error::Read(format!("{} is damaged", path.display())))??;
    Ok(Some(bytes))
}

/// Zeroes the size of the entries last written at `since` (seconds) or later;
/// `None` when `index` is cut short.
fn forget_sizes(
    index: &mut [u8],
    since: u64,
    hash_kind: gix::hash::Kind,
) -> Option<Result<(), Error>> {
    let hash_len = hash_kind.len_in_bytes();
    let version = u32_at(index, 4)?;
    let mut at = HEADER;
    let mut changed = false;
    for _ in 0..u32_at(index, 8)? {
        if u64::from(u32_at(index, at + MTIME)?) >= since && u32_at(index, at + SIZE)? != 0 {
            index.get_mut(at + SIZE..at + SIZE + 4)?.fill(0);
            changed = true;
        }
        let flags_at = at + OID + hash_len;
        let flags = u16::from_be_bytes(index.get(flags_at..flags_at + 2)?.try_into().ok()?);
        let mut path_at = flags_at + if flags & EXTENDED == 0 { 2 } else { 4 };
        if version == 4 {
            // How much of the previous path to drop, a varint, comes before the rest of this one.
            path_at += index.get(path_at..)?.iter().position(|b| b & 0x80 == 0)? + 1;
        }
        let end = path_at + index.get(path_at..)?.iter().position(|b| *b == 0)?;
        at = if version == 4 {
            end + 1
        } else {
            at + ((end - at) / 8 + 1) * 8
        };
    }
    let body = index.len().checked_sub(hash_len)?;
    // `index.skipHash` leaves zeros there.
    if changed && index[body..].iter().any(|b| *b != 0) {
        let mut hasher = gix::hash::hasher(hash_kind);
        hasher.update(&index[..body]);
        match hasher.try_finalize() {
            Ok(id) => index[body..].copy_from_slice(id.as_slice()),
            Err(e) => return Some(Err(read_err(e))),
        }
    }
    Some(Ok(()))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TestRepo;

    fn sizes(index: &Path) -> Vec<(String, u32)> {
        let file =
            gix::index::File::at(index, gix::hash::Kind::Sha1, false, Default::default()).unwrap();
        file.entries()
            .iter()
            .map(|e| (e.path(&file).to_string(), e.stat.size))
            .collect()
    }

    #[test]
    fn entries_as_new_as_the_index_lose_their_size_in_every_format() {
        for (version, skip_hash) in [("2", "false"), ("4", "false"), ("4", "true")] {
            let repo = TestRepo::init();
            for path in ["a.txt", "dir/bb.txt", "dir/ccc.txt", "z"] {
                repo.write(path, "text\n");
            }
            repo.git(&["config", "index.skipHash", skip_hash]);
            repo.git(&["update-index", "--index-version", version]);
            repo.git(&["add", "-A"]);
            // An extended entry, two bytes longer.
            repo.write("new.txt", "text\n");
            repo.git(&["add", "-N", "new.txt"]);
            let old = std::time::SystemTime::now() - std::time::Duration::from_secs(100);
            let file = std::fs::File::options()
                .write(true)
                .open(repo.path().join("dir/bb.txt"))
                .unwrap();
            file.set_modified(old).unwrap();
            repo.git(&["update-index", "-q", "--refresh"]);

            let index = repo.path().join(".git/index");
            let before = sizes(&index);
            let newest = std::fs::metadata(repo.path().join("a.txt"))
                .unwrap()
                .modified()
                .unwrap();
            let file = std::fs::File::options().write(true).open(&index).unwrap();
            file.set_modified(newest).unwrap();
            drop(file);

            let copy = read_index_copy(&index, gix::hash::Kind::Sha1)
                .unwrap()
                .unwrap();
            std::fs::write(&index, copy).unwrap();
            let after = sizes(&index);
            let old_entry = |s: &[(String, u32)]| s.iter().find(|e| e.0 == "dir/bb.txt").cloned();
            assert_eq!(old_entry(&after), old_entry(&before), "v{version}");
            assert!(after.iter().filter(|e| e.1 != 0).count() == 1, "{after:?}");
            assert_eq!(after.len(), 5);
            repo.git(&["fsck", "--strict"]);
            assert_eq!(repo.git(&["diff", "--name-only"]), "new.txt\n");
        }
    }

    #[test]
    fn an_older_index_is_copied_as_it_is_and_a_cut_one_refused() {
        let repo = TestRepo::init();
        repo.write("a.txt", "a\n").commit_all("init");
        let index = repo.path().join(".git/index");
        let bytes = std::fs::read(&index).unwrap();
        let file = std::fs::File::options().write(true).open(&index).unwrap();
        file.set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(100))
            .unwrap();
        drop(file);
        let copy = |path: &Path| read_index_copy(path, gix::hash::Kind::Sha1);
        assert_eq!(copy(&index).unwrap(), Some(bytes.clone()));
        std::fs::write(&index, &bytes[..40]).unwrap();
        assert!(copy(&index).unwrap_err().to_string().contains("damaged"));
        std::fs::remove_file(&index).unwrap();
        assert_eq!(copy(&index).unwrap(), None);
    }
}
