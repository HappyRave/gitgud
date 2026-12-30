use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use rayon::prelude::*;
use serde::Serialize;

use crate::cli::GitCli;
use crate::progress::Cancel;
use crate::repo::{Error, Repo};

/// What a repo's folder holds on this disk beside the files git follows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct DiskSpace {
    /// Folders git ignores (`Library`, `target`…), biggest first.
    pub ignored: Vec<DiskFolder>,
    /// Ignored files outside those folders.
    pub loose_bytes: u64,
    /// Git's own data, LFS objects included.
    pub git_bytes: u64,
    /// Folders that couldn't be read, so aren't counted.
    pub unread: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct DiskFolder {
    /// From the repo's root.
    pub path: String,
    pub bytes: u64,
}

impl Repo {
    /// Measures the ignored folders and `.git` by walking them, which takes seconds on big ones.
    ///
    /// # Errors
    /// [`Error::Cancelled`] after a cancel, [`Error::Command`] when git can't list what it ignores.
    pub fn disk_space(&self, git: &GitCli, cancel: &Cancel) -> Result<DiskSpace, Error> {
        let args = [
            "ls-files",
            "--others",
            "--ignored",
            "--exclude-standard",
            "--directory",
            "-z",
        ];
        let listed = git.run(self.root(), &args, None)?;
        let mut paths: Vec<&str> = listed.split('\0').filter(|p| !p.is_empty()).collect();
        paths.sort_unstable();
        // An untracked folder with only ignored things in it is listed beside them.
        let (folders, files): (Vec<&str>, Vec<&str>) = paths
            .iter()
            .enumerate()
            .filter(|(at, path)| {
                let next = paths.get(at + 1);
                !(path.ends_with('/') && next.is_some_and(|next| next.starts_with(**path)))
            })
            .map(|(_, path)| *path)
            .partition(|p| p.ends_with('/'));
        let walk = Walk {
            cancel,
            unread: AtomicUsize::new(0),
        };
        let mut ignored: Vec<DiskFolder> = crate::sync::io_pool().install(|| {
            folders
                .par_iter()
                .map(|path| DiskFolder {
                    path: path.trim_end_matches('/').to_owned(),
                    bytes: walk.size(&self.root().join(path)),
                })
                .collect()
        });
        ignored.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.path.cmp(&b.path)));
        let loose_bytes = files
            .iter()
            .filter_map(|path| std::fs::symlink_metadata(self.root().join(path)).ok())
            .map(|m| m.len())
            .sum();
        let git_bytes = walk.size(self.gix().common_dir());
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        Ok(DiskSpace {
            ignored,
            loose_bytes,
            git_bytes,
            unread: walk.unread.into_inner(),
        })
    }
}

struct Walk<'a> {
    cancel: &'a Cancel,
    unread: AtomicUsize,
}

impl Walk<'_> {
    /// The bytes under `dir`, links and junctions not followed.
    fn size(&self, dir: &Path) -> u64 {
        if self.cancel.is_cancelled() {
            return 0;
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            self.unread.fetch_add(1, Ordering::Relaxed);
            return 0;
        };
        let mut bytes = 0;
        let mut folders = Vec::new();
        for entry in entries.flatten() {
            match entry.file_type() {
                Ok(t) if t.is_dir() => folders.push(entry.path()),
                Ok(t) if t.is_file() => bytes += entry.metadata().map_or(0, |m| m.len()),
                _ => {}
            }
        }
        bytes + folders.par_iter().map(|f| self.size(f)).sum::<u64>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{TestRepo, cli};

    #[test]
    fn measures_ignored_folders_loose_files_and_git_s_own_data() {
        let test = TestRepo::init();
        test.write(".gitignore", "Library/\ntarget/\n*.log\n")
            .write("src/a.rs", "0123")
            .commit_all("init");
        test.write("Library/a/b.bin", "0123456789")
            .write("Library/c.bin", "01234")
            .write("tool/target/x", "0123456789012345678901234567890")
            .write("run.log", "012")
            .write("new.txt", "not ignored");
        let repo = crate::repo::open(test.path()).unwrap();
        let space = repo.disk_space(&cli(), &Cancel::default()).unwrap();
        let folders: Vec<_> = space
            .ignored
            .iter()
            .map(|f| (f.path.as_str(), f.bytes))
            .collect();
        assert_eq!(folders, [("tool/target", 31), ("Library", 15)]);
        assert_eq!((space.loose_bytes, space.unread), (3, 0));
        assert!(space.git_bytes > 0);
    }

    #[test]
    fn stops_when_cancelled() {
        let test = TestRepo::init();
        let repo = crate::repo::open(test.path()).unwrap();
        let cancel = Cancel::default();
        cancel.cancel();
        assert!(matches!(
            repo.disk_space(&cli(), &cancel),
            Err(Error::Cancelled)
        ));
    }
}
