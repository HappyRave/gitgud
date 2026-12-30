use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Path, PathBuf};

use gix::bstr::BStr;
use serde::{Deserialize, Serialize};

use crate::cli::GitCli;
pub(crate) use crate::diff::Versions;
use crate::diff::{
    DiffBlob, FileDiff, Hunk, LineKind, MAX_DIFF_BYTES, blob_bounded, blob_in_tree,
    blob_in_tree_bounded, file_diff_bounded, hunks_keeping_eol, is_binary_or_lfs, submodule_bytes,
};
use crate::lfs::parse_lfs_pointer;
use crate::paths::{quote, remove_worktree_path, symlink_git_bytes, work_tree_path};
use crate::repo::{Error, Repo, head_tree_or_empty, read_err};

/// Which half of a working-copy change: HEAD → index, or index → work tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum Side {
    Staged,
    Unstaged,
}

/// Identifies a hunk by its `@@` header, so a stale view can't stage the wrong lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct HunkHeader {
    pub old_start: u32,
    pub old_lines: u32,
    pub new_start: u32,
    pub new_lines: u32,
}

impl From<&Hunk> for HunkHeader {
    fn from(h: &Hunk) -> Self {
        Self {
            old_start: h.old_start,
            old_lines: h.old_lines,
            new_start: h.new_start,
            new_lines: h.new_lines,
        }
    }
}

/// Identifies specific changed line indices inside one hunk for line-level staging/discard.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LineSelect {
    pub hunk: HunkHeader,
    pub lines: Vec<usize>,
}

impl Repo {
    /// The diff of `path` on one side of the working copy. The work tree side is
    /// compared after git's to-git filters (autocrlf, eol), as `git diff` does.
    ///
    /// # Errors
    /// [`Error::Read`] when the path is conflicted or can't be read.
    pub fn worktree_file_diff(&self, path: &str, side: Side) -> Result<FileDiff, Error> {
        self.worktree_file_diff_with(path, side, false)
    }

    /// As [`Repo::worktree_file_diff`], optionally ignoring whitespace differences.
    ///
    /// # Errors
    /// [`Error::Read`] when the path is conflicted or can't be read.
    pub fn worktree_file_diff_with(
        &self,
        path: &str,
        side: Side,
        ignore_whitespace: bool,
    ) -> Result<FileDiff, Error> {
        let (old, new) = self.versions_bounded(path, side, MAX_DIFF_BYTES)?;
        let mut diff = file_diff_bounded(
            Some(self),
            path,
            old.as_ref(),
            new.as_ref(),
            ignore_whitespace,
        );
        if side == Side::Unstaged
            && let Some(meta) = diff.binary_meta.as_mut()
            && let Some(after) = meta.after.as_mut()
            && after.lfs
            && !after.hydrated
            && worktree_has_non_pointer(self.root(), path)
        {
            after.hydrated = true;
        }
        Ok(diff)
    }

    /// Stages one hunk of the unstaged diff of `path`.
    ///
    /// # Errors
    /// [`Error::Stale`] when the diff no longer has that hunk, [`Error::Command`]
    /// when git refuses the patch, [`Error::Refused`] for paths that only stage
    /// whole (new, deleted, binary or conflicted files).
    pub fn stage_hunk(&self, git: &GitCli, path: &str, hunk: HunkHeader) -> Result<(), Error> {
        self.apply_hunk(git, path, Side::Unstaged, hunk)
    }

    /// Stages only the selected line indices within one hunk of `path`.
    ///
    /// # Errors
    /// As [`Repo::stage_hunk`].
    pub fn stage_lines(&self, git: &GitCli, path: &str, select: &LineSelect) -> Result<(), Error> {
        self.apply_lines_to(git, path, Side::Unstaged, select, true)
    }

    /// Unstages one hunk of the staged diff of `path`.
    ///
    /// # Errors
    /// As [`Repo::stage_hunk`].
    pub fn unstage_hunk(&self, git: &GitCli, path: &str, hunk: HunkHeader) -> Result<(), Error> {
        self.apply_hunk(git, path, Side::Staged, hunk)
    }

    /// Unstages only the selected line indices within one hunk of `path`.
    ///
    /// # Errors
    /// As [`Repo::stage_hunk`].
    pub fn unstage_lines(
        &self,
        git: &GitCli,
        path: &str,
        select: &LineSelect,
    ) -> Result<(), Error> {
        self.apply_lines_to(git, path, Side::Staged, select, true)
    }

    /// Throws away one hunk of the unstaged diff of `path`: the work tree file
    /// gets that part of its staged version back. Destructive: record it with
    /// `OpLog::record_destructive`.
    ///
    /// # Errors
    /// As [`Repo::stage_hunk`].
    pub fn discard_hunk(&self, git: &GitCli, path: &str, hunk: HunkHeader) -> Result<(), Error> {
        self.apply_hunk_to(git, path, Side::Unstaged, hunk, false)
    }

    /// Discards only the selected line indices within one hunk of `path`. Destructive: record it
    /// with `OpLog::record_destructive`.
    ///
    /// # Errors
    /// As [`Repo::stage_hunk`].
    pub fn discard_lines(
        &self,
        git: &GitCli,
        path: &str,
        select: &LineSelect,
    ) -> Result<(), Error> {
        self.apply_lines_to(git, path, Side::Unstaged, select, false)
    }

    /// Throws away the unstaged changes of `paths`: tracked files go back to their
    /// staged version (staged changes stay), untracked files are deleted.
    /// Destructive: record it with `OpLog::record_destructive`.
    ///
    /// # Errors
    /// [`Error::Command`] when git can't restore a file, [`Error::Read`] when a
    /// file can't be deleted.
    pub fn discard(&self, git: &GitCli, paths: &[String]) -> Result<(), Error> {
        if paths.is_empty() {
            return Ok(());
        }
        let mut validated: Vec<(&str, PathBuf)> = Vec::with_capacity(paths.len());
        for p in paths {
            validated.push((p.as_str(), work_tree_path(self.root(), p)?));
        }
        let gix = self.gix();
        let index = self.cached_index()?;
        let head_tree = gix.head_tree().ok();
        let mut tracked: Vec<&str> = Vec::new();
        let mut untracked: Vec<PathBuf> = Vec::new();
        for (p, full) in validated {
            if let Some(range) = index.entry_range(BStr::new(p)) {
                if index.entries()[range].iter().any(|e| e.stage_raw() != 0) {
                    return Err(Error::Refused(format!(
                        "{p} is conflicted: resolve it instead of discarding"
                    )));
                }
                tracked.push(p);
            } else {
                match std::fs::symlink_metadata(&full) {
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                        let in_head = head_tree
                            .as_ref()
                            .and_then(|t| t.lookup_entry_by_path(p).ok().flatten())
                            .is_some();
                        if !in_head {
                            untracked.push(full);
                        }
                    }
                    Ok(_) => untracked.push(full),
                    Err(e) => return Err(read_err(e)),
                }
            }
        }
        self.with_paths(git, &["restore", "--worktree"], &tracked)?;
        for full in untracked {
            remove_worktree_path(&full).map_err(read_err)?;
        }
        Ok(())
    }

    /// Refuses to `what` when another program holds one of `paths` open in a way that
    /// keeps git from replacing it.
    ///
    /// # Errors
    /// [`Error::Refused`] naming the file.
    #[cfg(windows)]
    pub fn ensure_replaceable(&self, paths: &[String], what: &str) -> Result<(), Error> {
        use std::os::windows::fs::OpenOptionsExt;

        use rayon::prelude::*;

        const DELETE: u32 = 0x0001_0000;
        const WRITE: u32 = 0x0002;
        const SHARING_VIOLATION: i32 = 32;

        let in_use = |path: &String| {
            // A loaded library can be opened for deletion, but not deleted.
            let loadable = Path::new(path).extension().is_some_and(|ext| {
                ["dll", "exe"]
                    .iter()
                    .any(|known| ext.eq_ignore_ascii_case(known))
            });
            std::fs::OpenOptions::new()
                .access_mode(if loadable { DELETE | WRITE } else { DELETE })
                .open(self.root().join(path))
                .is_err_and(|e| e.raw_os_error() == Some(SHARING_VIOLATION))
        };
        let mut held: Vec<&String> = paths.par_iter().filter(|p| in_use(p)).collect();
        // A virus scanner or an indexer lets go of a file within moments.
        for delay in [20, 80, 200] {
            if held.is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(delay));
            held.retain(|p| in_use(p));
        }
        held.first()
            .map_or(Ok(()), |path| Err(in_use_by(what, path)))
    }

    #[cfg(not(windows))]
    pub fn ensure_replaceable(&self, _: &[String], _: &str) -> Result<(), Error> {
        Ok(())
    }

    fn apply_hunk(
        &self,
        git: &GitCli,
        path: &str,
        side: Side,
        wanted: HunkHeader,
    ) -> Result<(), Error> {
        self.apply_hunk_to(git, path, side, wanted, true)
    }

    /// Applies the reverse (staged side) or forward (unstaged side) of one hunk to
    /// the index, or with `to_index == false` reverses it in the work tree.
    fn apply_hunk_to(
        &self,
        git: &GitCli,
        path: &str,
        side: Side,
        wanted: HunkHeader,
        to_index: bool,
    ) -> Result<(), Error> {
        self.apply_patch(git, path, side, wanted, to_index, |hunk, raw| {
            Ok((
                patch(path, hunk, raw, false),
                side == Side::Staged || !to_index,
            ))
        })
    }

    fn apply_lines_to(
        &self,
        git: &GitCli,
        path: &str,
        side: Side,
        select: &LineSelect,
        to_index: bool,
    ) -> Result<(), Error> {
        let chosen: BTreeSet<usize> = select.lines.iter().copied().collect();
        let forward = side == Side::Unstaged && to_index;
        self.apply_patch(git, path, side, select.hunk, to_index, |hunk, raw| {
            Ok((patch_lines(path, hunk, raw, &chosen, forward)?, false))
        })
    }

    fn apply_patch(
        &self,
        git: &GitCli,
        path: &str,
        side: Side,
        wanted: HunkHeader,
        to_index: bool,
        build_patch: impl FnOnce(&Hunk, &[&[u8]]) -> Result<(Vec<u8>, bool), Error>,
    ) -> Result<(), Error> {
        let (Some(old), Some(new)) = self.versions_bounded(path, side, MAX_DIFF_BYTES)? else {
            return Err(Error::Refused(format!(
                "{path} is new or deleted: stage or unstage the whole file"
            )));
        };
        let (DiffBlob::Bytes(old), DiffBlob::Bytes(new)) = (old, new) else {
            return Err(Error::Refused(format!(
                "{path} is too big to split: stage or unstage the whole file"
            )));
        };
        if is_binary_or_lfs(&old) || is_binary_or_lfs(&new) {
            return Err(Error::Refused(format!(
                "{path} is binary: stage or unstage the whole file"
            )));
        }
        let (old_s, new_s) = (String::from_utf8_lossy(&old), String::from_utf8_lossy(&new));
        let hunk = hunks_keeping_eol(&old_s, &new_s)
            .into_iter()
            .find(|h| HunkHeader::from(h) == wanted)
            .ok_or_else(|| Error::Stale(path.to_owned()))?;

        let raw = raw_lines(path, &hunk, &old, &new)?;
        let (patch_bytes, reverse) = build_patch(&hunk, &raw)?;
        let mut args = vec!["apply", "--whitespace=nowarn"];
        if to_index {
            args.push("--cached");
        }
        if reverse {
            args.push("--reverse");
        }
        args.push("-");
        git.run(self.root(), &args, Some(&patch_bytes)).map(drop)
    }

    pub(crate) fn versions_bounded(
        &self,
        path: &str,
        side: Side,
        max_bytes: usize,
    ) -> Result<(Option<DiffBlob>, Option<DiffBlob>), Error> {
        let repo = self.gix();
        let index = self.cached_index()?;
        let entry = match index.entry_range(BStr::new(path)) {
            Some(range) => {
                let entries = &index.entries()[range];
                if entries.iter().any(|e| e.stage_raw() != 0) {
                    return Err(Error::Refused(format!(
                        "{path} is conflicted: resolve it, then stage the whole file"
                    )));
                }
                entries.first()
            }
            None => None,
        };
        let index_blob = match entry {
            Some(e) => index_bytes_bounded(&repo, e, max_bytes)?,
            None => None,
        };
        match side {
            Side::Staged => Ok((
                blob_in_tree_bounded(&repo, &head_tree_or_empty(&repo)?, path, max_bytes)?,
                index_blob,
            )),
            Side::Unstaged => {
                let old_is_lfs = matches!(
                    &index_blob,
                    Some(DiffBlob::Bytes(b)) if parse_lfs_pointer(b).is_some()
                );
                let new_blob = if !old_is_lfs
                    && let Ok(full) = work_tree_path(self.root(), path)
                    && let Ok(meta) = std::fs::symlink_metadata(&full)
                    && meta.is_file()
                    && meta.len() > max_bytes as u64
                {
                    Some(DiffBlob::TooBig(meta.len()))
                } else {
                    self.worktree_as_git(&repo, path)?.map(DiffBlob::Bytes)
                };
                Ok((index_blob, new_blob))
            }
        }
    }

    pub fn versions(&self, path: &str, side: Side) -> Result<Versions, Error> {
        let repo = self.gix();
        let index = self.cached_index()?;
        let entry = match index.entry_range(BStr::new(path)) {
            Some(range) => {
                let entries = &index.entries()[range];
                if entries.iter().any(|e| e.stage_raw() != 0) {
                    return Err(Error::Refused(format!(
                        "{path} is conflicted: resolve it, then stage the whole file"
                    )));
                }
                entries.first()
            }
            None => None,
        };
        let index_blob = match entry {
            Some(e) => index_bytes(&repo, e)?,
            None => None,
        };

        match side {
            Side::Staged => Ok(Versions {
                old: blob_in_tree(&repo, &head_tree_or_empty(&repo)?, path)?,
                new: index_blob,
            }),
            Side::Unstaged => Ok(Versions {
                old: index_blob,
                new: self.worktree_as_git(&repo, path)?,
            }),
        }
    }

    /// Returns every hunk (preserving exact line endings) along with its unified patch for `path` on `side`,
    /// none for a binary file or one too big to diff.
    pub(crate) fn side_hunks_with_patches(
        &self,
        path: &str,
        side: Side,
    ) -> Result<Vec<(Hunk, Vec<u8>)>, Error> {
        let (old, new) = self.versions_bounded(path, side, MAX_DIFF_BYTES)?;
        let is_new = old.is_none();
        let empty = || DiffBlob::Bytes(Vec::new());
        let (DiffBlob::Bytes(old), DiffBlob::Bytes(new)) =
            (old.unwrap_or_else(empty), new.unwrap_or_else(empty))
        else {
            return Ok(Vec::new());
        };
        if is_binary_or_lfs(&old) || is_binary_or_lfs(&new) {
            return Ok(Vec::new());
        }
        let (old_s, new_s) = (String::from_utf8_lossy(&old), String::from_utf8_lossy(&new));
        hunks_keeping_eol(&old_s, &new_s)
            .into_iter()
            .map(|h| {
                let raw = raw_lines(path, &h, &old, &new)?;
                let patch = patch(path, &h, &raw, is_new);
                Ok((h, patch))
            })
            .collect()
    }

    /// The work tree file converted to its git form, `None` when it's gone.
    pub(crate) fn worktree_as_git(
        &self,
        repo: &gix::Repository,
        path: &str,
    ) -> Result<Option<Vec<u8>>, Error> {
        let (mut pipeline, index) = repo.filter_pipeline(None).map_err(read_err)?;
        self.worktree_as_git_with(&mut pipeline, &index, path)
    }

    /// Converts `path` from the work tree using an already-initialized `filter_pipeline`
    /// and index state (avoids re-parsing `.git/index` and `.gitattributes` per file in batches).
    pub(crate) fn worktree_as_git_with(
        &self,
        pipeline: &mut gix::filter::Pipeline<'_>,
        index: &gix::index::State,
        path: &str,
    ) -> Result<Option<Vec<u8>>, Error> {
        let full = work_tree_path(self.root(), path)?;
        let meta = match std::fs::symlink_metadata(&full) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(read_err(e)),
        };
        if meta.file_type().is_symlink() {
            let target = std::fs::read_link(&full).map_err(read_err)?;
            return Ok(Some(symlink_git_bytes(&target)));
        }
        if meta.is_dir() {
            if let Ok(sub) = gix::open(&full)
                && let Ok(head_id) = sub.head_id()
            {
                return Ok(Some(submodule_bytes(head_id.detach())));
            }
            return Ok(None);
        }
        let file = match std::fs::File::open(&full) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(read_err(e)),
        };
        let outcome = pipeline
            .convert_to_git(file, Path::new(path), index)
            .map_err(read_err)?;
        let mut out = Vec::new();
        use gix::filter::plumbing::pipeline::convert::ToGitOutcome;
        match outcome {
            ToGitOutcome::Unchanged(mut r) => r.read_to_end(&mut out).map(drop),
            ToGitOutcome::Process(mut r) => r.read_to_end(&mut out).map(drop),
            ToGitOutcome::Buffer(b) => {
                out.extend_from_slice(b);
                Ok(())
            }
        }
        .map_err(read_err)?;
        Ok(Some(out))
    }
}

pub(crate) fn in_use_by(what: &str, path: &str) -> Error {
    Error::Refused(format!(
        "can't {what}: another program is using {path}. Close it there, then try again"
    ))
}

/// Writes `bytes` (git form) to `path` in the work tree through `gix`'s filters (autocrlf...).
pub(crate) fn write_from_git(
    gix: &gix::Repository,
    root: &Path,
    path: &str,
    bytes: &[u8],
) -> Result<(), Error> {
    use gix::filter::plumbing::driver::apply::Delay;
    use gix::filter::plumbing::pipeline::convert::to_worktree::Options;

    let dest = work_tree_path(root, path)?;
    let (mut pipeline, _index) = gix.filter_pipeline(None).map_err(read_err)?;
    let options = Options {
        can_delay: Delay::Forbid,
        ..Options::default()
    };
    let mut converted = pipeline
        .convert_to_worktree(bytes, BStr::new(path), options)
        .map_err(read_err)?;
    let mut out = Vec::new();
    converted.read_to_end(&mut out).map_err(read_err)?;
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(read_err)?;
    }
    std::fs::write(dest, out).map_err(read_err)
}

/// What `entry` holds as diffs show it: its blob, or a submodule's commit line.
pub(crate) fn index_bytes_bounded(
    repo: &gix::Repository,
    entry: &gix::index::Entry,
    max_bytes: usize,
) -> Result<Option<DiffBlob>, Error> {
    if entry.mode.is_submodule() {
        return Ok(Some(DiffBlob::Bytes(submodule_bytes(entry.id))));
    }
    let blob = entry
        .mode
        .to_tree_entry_mode()
        .is_some_and(|m| m.is_blob_or_symlink());
    if !blob {
        return Ok(None);
    }
    blob_bounded(repo, entry.id, max_bytes).map(Some)
}

pub(crate) fn index_bytes(
    repo: &gix::Repository,
    entry: &gix::index::Entry,
) -> Result<Option<Vec<u8>>, Error> {
    if entry.mode.is_submodule() {
        return Ok(Some(submodule_bytes(entry.id)));
    }
    let blob = entry
        .mode
        .to_tree_entry_mode()
        .is_some_and(|m| m.is_blob_or_symlink());
    if !blob {
        return Ok(None);
    }
    repo.find_blob(entry.id)
        .map(|mut b| Some(b.take_data()))
        .map_err(read_err)
}

pub fn worktree_has_non_pointer(root: &Path, path: &str) -> bool {
    let Ok(full) = work_tree_path(root, path) else {
        return false;
    };
    let Ok(meta) = std::fs::symlink_metadata(&full) else {
        return false;
    };
    if meta.file_type().is_symlink() || !meta.is_file() {
        return false;
    }
    let Ok(mut file) = std::fs::File::open(full) else {
        return false;
    };
    let mut head = [0u8; 256];
    let Ok(n) = file.read(&mut head) else {
        return false;
    };
    parse_lfs_pointer(&head[..n]).is_none()
}

/// Each line of `hunk` as its exact bytes in `old` / `new`. Hunks are found on
/// text decoded lossily, so non-UTF-8 bytes would otherwise come back as U+FFFD.
fn raw_lines<'a>(
    path: &str,
    hunk: &Hunk,
    old: &'a [u8],
    new: &'a [u8],
) -> Result<Vec<&'a [u8]>, Error> {
    let start = |start: u32, len: u32| {
        if len == 0 {
            start as usize
        } else {
            start.saturating_sub(1) as usize
        }
    };
    let mut old_lines = old
        .split_inclusive(|b| *b == b'\n')
        .skip(start(hunk.old_start, hunk.old_lines));
    let mut new_lines = new
        .split_inclusive(|b| *b == b'\n')
        .skip(start(hunk.new_start, hunk.new_lines));
    let mut raw = Vec::with_capacity(hunk.lines.len());
    for line in &hunk.lines {
        let bytes = match line.kind {
            LineKind::Context => {
                new_lines.next();
                old_lines.next()
            }
            LineKind::Removed => old_lines.next(),
            LineKind::Added => new_lines.next(),
        };
        match bytes {
            Some(b) if String::from_utf8_lossy(b) == line.text => raw.push(b),
            _ => return Err(Error::Stale(path.to_owned())),
        }
    }
    Ok(raw)
}

fn push_line(out: &mut Vec<u8>, prefix: u8, bytes: &[u8]) {
    out.push(prefix);
    out.extend_from_slice(bytes);
    if !bytes.ends_with(b"\n") {
        out.extend_from_slice(b"\n\\ No newline at end of file\n");
    }
}

/// A one-hunk patch git can apply, from `raw` (the hunk's lines as exact bytes,
/// see [`raw_lines`]); `new_file` patches against `/dev/null`.
pub(crate) fn patch(path: &str, hunk: &Hunk, raw: &[&[u8]], new_file: bool) -> Vec<u8> {
    let old_name = if new_file {
        "/dev/null".to_owned()
    } else {
        quote(&format!("a/{path}"))
    };
    let mut out = format!(
        "--- {old_name}\n+++ {}\n@@ -{},{} +{},{} @@\n",
        quote(&format!("b/{path}")),
        hunk.old_start,
        hunk.old_lines,
        hunk.new_start,
        hunk.new_lines
    )
    .into_bytes();
    for (line, bytes) in hunk.lines.iter().zip(raw) {
        let prefix = match line.kind {
            LineKind::Context => b' ',
            LineKind::Added => b'+',
            LineKind::Removed => b'-',
        };
        push_line(&mut out, prefix, bytes);
    }
    out
}

/// Builds a partial patch applying only the selected line indices within `hunk`.
/// When `forward` is `true`, the patch transforms `old` toward `new` (for `stage_lines`).
/// When `forward` is `false`, the patch transforms `new` directly back toward `old`
/// (for `unstage_lines` and `discard_lines` without `--reverse`).
fn patch_lines(
    path: &str,
    hunk: &Hunk,
    raw: &[&[u8]],
    selected: &BTreeSet<usize>,
    forward: bool,
) -> Result<Vec<u8>, Error> {
    let mut planned: Vec<(u8, &[u8])> = Vec::with_capacity(hunk.lines.len());
    let mut before_count = 0u32;
    let mut after_count = 0u32;
    let mut applied_any = false;

    for (idx, line) in hunk.lines.iter().enumerate() {
        let is_selected = selected.contains(&idx);
        let emitted = match (forward, line.kind) {
            (_, LineKind::Context) => {
                before_count += 1;
                after_count += 1;
                Some(b' ')
            }
            (true, LineKind::Removed) => {
                if is_selected {
                    applied_any = true;
                    before_count += 1;
                    Some(b'-')
                } else {
                    before_count += 1;
                    after_count += 1;
                    Some(b' ')
                }
            }
            (true, LineKind::Added) => {
                if is_selected {
                    applied_any = true;
                    after_count += 1;
                    Some(b'+')
                } else {
                    None
                }
            }
            (false, LineKind::Added) => {
                if is_selected {
                    applied_any = true;
                    before_count += 1;
                    Some(b'-')
                } else {
                    before_count += 1;
                    after_count += 1;
                    Some(b' ')
                }
            }
            (false, LineKind::Removed) => {
                if is_selected {
                    applied_any = true;
                    after_count += 1;
                    Some(b'+')
                } else {
                    None
                }
            }
        };
        if let Some(prefix) = emitted {
            planned.push((prefix, raw[idx]));
        }
    }

    if !applied_any {
        return Err(Error::Refused("no changed lines selected".into()));
    }

    let eol: &[u8] = if planned.iter().any(|(_, b)| b.ends_with(b"\r\n")) {
        b"\r\n"
    } else {
        b"\n"
    };
    let mut body = Vec::new();
    for (i, &(prefix, bytes)) in planned.iter().enumerate() {
        if bytes.ends_with(b"\n") {
            push_line(&mut body, prefix, bytes);
            continue;
        }
        let has_later_after = planned[i + 1..]
            .iter()
            .any(|(p, _)| *p == b' ' || *p == b'+');
        match prefix {
            b' ' if has_later_after => {
                push_line(&mut body, b'-', bytes);
                body.push(b'+');
                body.extend_from_slice(bytes);
                body.extend_from_slice(eol);
            }
            b'+' if has_later_after => {
                body.push(b'+');
                body.extend_from_slice(bytes);
                body.extend_from_slice(eol);
            }
            _ => push_line(&mut body, prefix, bytes),
        }
    }

    let before_start = if forward {
        hunk.old_start
    } else {
        hunk.new_start
    };
    let after_start = if after_count == 0 {
        before_start.saturating_sub(1)
    } else if before_start == 0 {
        1
    } else {
        before_start
    };
    let mut out = format!(
        "--- {}\n+++ {}\n@@ -{before_start},{before_count} +{after_start},{after_count} @@\n",
        quote(&format!("a/{path}")),
        quote(&format!("b/{path}")),
    )
    .into_bytes();
    out.extend_from_slice(&body);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_byte_tracked_file_diff_header_is_not_dev_null() {
        let repo = crate::testing::TestRepo::init();
        repo.write("empty.txt", "").commit_all("empty");
        repo.write("empty.txt", "hello\n");
        let opened = crate::repo::open(repo.path()).unwrap();
        let patches = opened
            .side_hunks_with_patches("empty.txt", Side::Unstaged)
            .unwrap();
        assert_eq!(patches.len(), 1);
        let text = String::from_utf8_lossy(&patches[0].1);
        assert!(text.contains("--- a/empty.txt\n"), "{text}");
        assert!(!text.contains("/dev/null"), "{text}");
    }

    #[test]
    fn a_file_too_big_to_diff_has_no_hunks_and_is_staged_whole() {
        let repo = crate::testing::TestRepo::init();
        repo.write("big.txt", "a\n").commit_all("small");
        repo.write("big.txt", &"b\n".repeat(MAX_DIFF_BYTES / 2 + 1));
        let opened = crate::repo::open(repo.path()).unwrap();
        let hunks = opened
            .side_hunks_with_patches("big.txt", Side::Unstaged)
            .unwrap();
        assert!(hunks.is_empty());
        let hunk = HunkHeader {
            old_start: 1,
            old_lines: 1,
            new_start: 1,
            new_lines: 1,
        };
        let err = opened
            .stage_hunk(&crate::testing::cli(), "big.txt", hunk)
            .unwrap_err();
        assert!(err.to_string().contains("too big"), "{err}");
    }

    #[test]
    fn discard_and_write_from_git_refuse_paths_outside_work_tree() {
        let outside_dir = tempfile::tempdir().unwrap();
        let outside_file = outside_dir.path().join("keep.txt");
        std::fs::write(&outside_file, "precious").unwrap();

        let repo = crate::testing::TestRepo::init();
        repo.write("tracked.txt", "original\n").commit_all("init");
        repo.write("tracked.txt", "edited\n");
        let opened = crate::repo::open(repo.path()).unwrap();
        let git = crate::testing::cli();

        for bad in [
            "../outside.txt".to_owned(),
            ".git/config".to_owned(),
            outside_file.to_string_lossy().into_owned(),
        ] {
            let err = opened
                .discard(&git, &["tracked.txt".to_owned(), bad.clone()])
                .unwrap_err();
            assert!(matches!(err, Error::Refused(_)), "{bad}: {err:?}");
            assert_eq!(
                std::fs::read_to_string(repo.path().join("tracked.txt")).unwrap(),
                "edited\n",
                "earlier valid path must not be discarded when a later path is refused"
            );
            assert!(outside_file.exists());
            assert!(repo.path().join(".git/config").exists());

            let err = write_from_git(&opened.gix(), opened.root(), &bad, b"x").unwrap_err();
            assert!(matches!(err, Error::Refused(_)), "{bad}: {err:?}");
        }
    }
}
