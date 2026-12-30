use std::path::Path;

use serde::Deserialize;

use crate::cli::GitCli;
use crate::lfs::{lfs_is_hydrated, lfs_object_path, lfs_pointer_blob, parse_lfs_pointer};
use crate::repo::{Error, Repo, read_err};
use crate::sync::lock;

/// One LFS file at HEAD or staged, from `git lfs ls-files --json`.
#[derive(Debug, Clone, Deserialize)]
pub(super) struct LfsFile {
    pub(super) name: String,
    #[serde(default)]
    pub(super) oid: String,
    pub(super) size: u64,
    /// Its content is in the work tree (not a pointer).
    #[serde(default)]
    pub(super) checkout: bool,
}

#[derive(Deserialize)]
struct LsFiles {
    files: Option<Vec<LfsFile>>,
}

#[derive(Default)]
pub(super) struct LfsListingCache(pub(super) Option<(u64, crate::repo::LfsListing)>);

/// HEAD's and the staged LFS files. `git lfs ls-files` reads every blob (2.6 s on a
/// 9,000-file project), so its list is kept until HEAD or the staged blobs change; whether
/// each file's content is here is read from the work tree every time.
pub(super) fn lfs_files(git: &GitCli, repo: &Repo) -> Result<Vec<LfsFile>, Error> {
    let key = listing_key(repo)?;
    let slot = repo.caches.get::<LfsListingCache>();
    let kept = match lock(&slot).0.as_ref() {
        Some((k, list)) if *k == key => Some(list.clone()),
        _ => None,
    };
    let list = match kept {
        Some(list) => list,
        None => {
            let list: crate::repo::LfsListing = std::sync::Arc::new(
                ls_files(git, repo)?
                    .into_iter()
                    .map(|f| (f.name, f.oid, f.size))
                    .collect(),
            );
            lock(&slot).0 = Some((key, list.clone()));
            list
        }
    };
    use rayon::prelude::*;
    Ok(list
        .par_iter()
        .map(|(name, oid, size)| LfsFile {
            checkout: checked_out(repo, name, oid, *size),
            name: name.clone(),
            oid: oid.clone(),
            size: *size,
        })
        .collect())
}

/// What `git lfs ls-files` lists from: HEAD and staged LFS pointer differences (ignoring
/// non-LFS index edits and stat data rewritten by `git status`).
pub(super) fn listing_key(repo: &Repo) -> Result<u64, Error> {
    use std::hash::{Hash, Hasher};
    let gix = repo.gix();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let head_id = gix.head_id().ok().map(|id| id.detach());
    head_id.hash(&mut h);
    let index = repo.cached_index()?;
    let is_lfs_blob = |id: &gix::hash::oid| matches!(lfs_pointer_blob(&gix, id), Ok(Some(_)));
    if let Ok(commit) = gix.head_commit()
        && let Ok(tree) = commit.tree()
    {
        use gix::diff::index::ChangeRef;
        gix.tree_index_status(
            &tree.id,
            &index,
            None,
            gix::status::tree_index::TrackRenames::Disabled,
            |change, _, _| {
                let (loc, old_id, new_id) = match &change {
                    ChangeRef::Addition { location, id, .. } => {
                        (location.as_ref(), None, Some(id.as_ref()))
                    }
                    ChangeRef::Deletion { location, id, .. } => {
                        (location.as_ref(), Some(id.as_ref()), None)
                    }
                    ChangeRef::Modification {
                        location,
                        previous_id,
                        id,
                        ..
                    } => (
                        location.as_ref(),
                        Some(previous_id.as_ref()),
                        Some(id.as_ref()),
                    ),
                    ChangeRef::Rewrite { .. } => {
                        return Ok::<_, gix::Error>(gix::diff::index::Action::Continue(()));
                    }
                };
                if old_id.is_some_and(is_lfs_blob) || new_id.is_some_and(is_lfs_blob) {
                    loc.hash(&mut h);
                    old_id.map(gix::hash::oid::to_owned).hash(&mut h);
                    new_id.map(gix::hash::oid::to_owned).hash(&mut h);
                }
                Ok::<_, gix::Error>(gix::diff::index::Action::Continue(()))
            },
        )
        .map_err(read_err)?;
    } else {
        for e in index.entries() {
            if is_lfs_blob(&e.id) {
                e.path(&index).hash(&mut h);
                e.id.hash(&mut h);
            }
        }
    }
    Ok(h.finish())
}

/// Whether the work tree holds `path`'s content (matching `size` and hydrated LFS prefix when known).
pub(super) fn checked_out(repo: &Repo, path: &str, oid: &str, size: u64) -> bool {
    use std::io::Read;
    let file = repo.root().join(path);
    let Ok(m) = std::fs::metadata(&file) else {
        return false;
    };
    if !m.is_file() || m.len() != size {
        return false;
    }
    if size <= 1024 {
        let Ok(bytes) = std::fs::read(&file) else {
            return false;
        };
        if parse_lfs_pointer(&bytes).is_some() {
            return false;
        }
        if !oid.is_empty() && lfs_is_hydrated(repo, oid) {
            return std::fs::read(lfs_object_path(repo, oid)).ok().as_ref() == Some(&bytes);
        }
        return true;
    }
    if !oid.is_empty() && lfs_is_hydrated(repo, oid) {
        const PREFIX_BYTES: usize = 4096;
        let mut wt_buf = [0u8; PREFIX_BYTES];
        let mut obj_buf = [0u8; PREFIX_BYTES];
        let read_prefix = |p: &Path, dst: &mut [u8]| -> Option<usize> {
            let mut f = std::fs::File::open(p).ok()?;
            let mut n = 0;
            while n < dst.len() {
                match f.read(&mut dst[n..]) {
                    Ok(0) => break,
                    Ok(k) => n += k,
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(_) => return None,
                }
            }
            Some(n)
        };
        let Some(wn) = read_prefix(&file, &mut wt_buf) else {
            return false;
        };
        let Some(on) = read_prefix(&lfs_object_path(repo, oid), &mut obj_buf) else {
            return false;
        };
        return wn == on && wt_buf[..wn] == obj_buf[..on];
    }
    true
}

fn ls_files(git: &GitCli, repo: &Repo) -> Result<Vec<LfsFile>, Error> {
    let (code, out, err) = git.run_status(repo.root(), &["lfs", "ls-files", "--json"], None)?;
    if code != 0 {
        // An unborn HEAD has no LFS files yet.
        if repo.gix().head_commit().is_err() {
            return Ok(Vec::new());
        }
        return Err(Error::Command {
            command: "git lfs ls-files --json".into(),
            message: err.trim().to_owned(),
        });
    }
    let parsed: LsFiles = serde_json::from_str(&out)
        .map_err(|e| Error::Read(format!("git lfs ls-files --json: {e}")))?;
    Ok(parsed.files.unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listing_key_ignores_non_lfs_edits_and_checked_out_verifies_hydrated_prefix() {
        let repo = crate::testing::TestRepo::init();
        let big_payload = vec![0x42u8; 8192];
        let small_payload = b"hello lfs world";
        let ptr = format!(
            "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize {}\n",
            "a".repeat(64),
            big_payload.len()
        );
        repo.write("plain.txt", "v1\n")
            .write("Assets/big.bin", &ptr)
            .commit_all("init");
        let r = crate::repo::open(repo.path()).unwrap();
        let k1 = listing_key(&r).unwrap();

        repo.write("plain.txt", "v2 modified\n");
        repo.git(&["add", "plain.txt"]);
        let k2 = listing_key(&r).unwrap();
        assert_eq!(k1, k2, "non-LFS staged edits should not bust listing_key");

        let oid_a = "b".repeat(64);
        let obj_path = lfs_object_path(&r, &oid_a);
        std::fs::create_dir_all(obj_path.parent().unwrap()).unwrap();
        std::fs::write(&obj_path, &big_payload).unwrap();
        std::fs::write(repo.path().join("Assets/big.bin"), &big_payload).unwrap();
        assert!(checked_out(
            &r,
            "Assets/big.bin",
            &oid_a,
            big_payload.len() as u64
        ));

        let mut wrong_big = vec![0x99u8; 8192];
        wrong_big[4095] = 0x00;
        std::fs::write(repo.path().join("Assets/big.bin"), &wrong_big).unwrap();
        assert!(!checked_out(
            &r,
            "Assets/big.bin",
            &oid_a,
            big_payload.len() as u64
        ));

        let oid_s = "c".repeat(64);
        let small_obj = lfs_object_path(&r, &oid_s);
        std::fs::create_dir_all(small_obj.parent().unwrap()).unwrap();
        std::fs::write(&small_obj, small_payload).unwrap();
        std::fs::write(repo.path().join("Assets/small.bin"), small_payload).unwrap();
        assert!(checked_out(
            &r,
            "Assets/small.bin",
            &oid_s,
            small_payload.len() as u64
        ));
        std::fs::write(repo.path().join("Assets/small.bin"), b"wrong small lfs").unwrap();
        assert!(!checked_out(
            &r,
            "Assets/small.bin",
            &oid_s,
            small_payload.len() as u64
        ));
    }
}
