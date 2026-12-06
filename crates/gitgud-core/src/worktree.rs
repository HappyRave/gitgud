use std::collections::BTreeSet;
use std::io::Read;
use std::path::Path;

use gix::bstr::BStr;
use serde::{Deserialize, Serialize};

use crate::cli::GitCli;
use crate::diff::{
    FileDiff, Hunk, LineKind, file_diff_in_repo, hunks_keeping_eol, is_binary_or_lfs,
};
use crate::lfs::parse_lfs_pointer;
use crate::repo::{Error, Repo, read_err};

/// Which half of a working-copy change: HEAD → index, or index → work tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Side {
    Staged,
    Unstaged,
}

/// Identifies a hunk by its `@@` header, so a stale view can't stage the wrong lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LineSelect {
    pub hunk: HunkHeader,
    pub lines: Vec<usize>,
}

/// Both versions of a path for one side, `None` where the path doesn't exist.
pub(crate) struct Versions {
    pub(crate) old: Option<Vec<u8>>,
    pub(crate) new: Option<Vec<u8>>,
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
        let v = self.versions(path, side)?;
        let mut diff = file_diff_in_repo(
            Some(self),
            path,
            v.old.as_deref(),
            v.new.as_deref(),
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
    /// [`crate::oplog::OpLog::record_destructive`].
    ///
    /// # Errors
    /// As [`Repo::stage_hunk`].
    pub fn discard_hunk(&self, git: &GitCli, path: &str, hunk: HunkHeader) -> Result<(), Error> {
        self.apply_hunk_to(git, path, Side::Unstaged, hunk, false)
    }

    /// Discards only the selected line indices within one hunk of `path`. Destructive: record it
    /// with [`crate::oplog::OpLog::record_destructive`].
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
    /// Destructive: record it with [`crate::oplog::OpLog::record_destructive`].
    ///
    /// # Errors
    /// [`Error::Command`] when git can't restore a file, [`Error::Read`] when a
    /// file can't be deleted.
    pub fn discard(&self, git: &GitCli, paths: &[String]) -> Result<(), Error> {
        if paths.is_empty() {
            return Ok(());
        }
        let gix = self.gix();
        let index = gix.index_or_empty().map_err(read_err)?;
        let head_tree = gix.head_tree().ok();
        let mut tracked: Vec<&str> = Vec::new();
        let mut untracked: Vec<&str> = Vec::new();
        for p in paths {
            if let Some(range) = index.entry_range(BStr::new(p.as_str())) {
                if index.entries()[range].iter().any(|e| e.stage_raw() != 0) {
                    return Err(Error::Refused(format!(
                        "{p} is conflicted: resolve it instead of discarding"
                    )));
                }
                tracked.push(p.as_str());
            } else {
                let full = self.root().join(p);
                match std::fs::symlink_metadata(&full) {
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                        let in_head = head_tree
                            .as_ref()
                            .and_then(|t| t.lookup_entry_by_path(p).ok().flatten())
                            .is_some();
                        if !in_head {
                            untracked.push(p.as_str());
                        }
                    }
                    Ok(_) => untracked.push(p.as_str()),
                    Err(e) => return Err(read_err(e)),
                }
            }
        }
        if !tracked.is_empty() {
            git.run(
                self.root(),
                &[
                    "--literal-pathspecs",
                    "restore",
                    "--worktree",
                    "--pathspec-from-file=-",
                    "--pathspec-file-nul",
                ],
                Some(tracked.join("\0").as_bytes()),
            )?;
        }
        for path in untracked {
            remove_worktree_path(&self.root().join(path)).map_err(read_err)?;
        }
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
        let v = self.versions(path, side)?;
        let (Some(old), Some(new)) = (v.old, v.new) else {
            return Err(Error::Refused(format!(
                "{path} is new or deleted: stage or unstage the whole file"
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
        let patch = patch(path, &hunk, &raw, false);
        let mut args = vec!["apply", "--whitespace=nowarn"];
        if to_index {
            args.push("--cached");
        }
        if side == Side::Staged || !to_index {
            args.push("--reverse");
        }
        args.push("-");
        git.run(self.root(), &args, Some(&patch)).map(drop)
    }

    fn apply_lines_to(
        &self,
        git: &GitCli,
        path: &str,
        side: Side,
        select: &LineSelect,
        to_index: bool,
    ) -> Result<(), Error> {
        let v = self.versions(path, side)?;
        let (Some(old), Some(new)) = (v.old, v.new) else {
            return Err(Error::Refused(format!(
                "{path} is new or deleted: stage or unstage the whole file"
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
            .find(|h| HunkHeader::from(h) == select.hunk)
            .ok_or_else(|| Error::Stale(path.to_owned()))?;

        let raw = raw_lines(path, &hunk, &old, &new)?;
        let chosen: BTreeSet<usize> = select.lines.iter().copied().collect();
        let forward = side == Side::Unstaged && to_index;
        let patch = patch_lines(path, &hunk, &raw, &chosen, forward)?;
        let mut args = vec!["apply", "--whitespace=nowarn"];
        if to_index {
            args.push("--cached");
        }
        args.push("-");
        git.run(self.root(), &args, Some(&patch)).map(drop)
    }

    pub(crate) fn versions(&self, path: &str, side: Side) -> Result<Versions, Error> {
        let repo = self.gix();
        let index = repo.index_or_empty().map_err(read_err)?;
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
            Some(e) if e.mode.is_submodule() => {
                Some(format!("Subproject commit {}\n", e.id).into_bytes())
            }
            Some(e)
                if e.mode
                    .to_tree_entry_mode()
                    .is_some_and(|m| m.is_blob_or_symlink()) =>
            {
                Some(
                    repo.find_blob(e.id)
                        .map(|b| b.data.clone())
                        .map_err(read_err)?,
                )
            }
            _ => None,
        };

        match side {
            Side::Staged => {
                let head = match repo.head_tree() {
                    Ok(tree) => match tree.lookup_entry_by_path(path).map_err(read_err)? {
                        Some(e) if e.mode().is_blob_or_symlink() => Some(
                            repo.find_blob(e.object_id())
                                .map_err(read_err)?
                                .data
                                .clone(),
                        ),
                        Some(e) if e.mode().is_commit() => {
                            Some(format!("Subproject commit {}\n", e.object_id()).into_bytes())
                        }
                        _ => None,
                    },
                    // Unborn HEAD: nothing committed yet.
                    Err(_) if repo.head().map_err(read_err)?.is_unborn() => None,
                    Err(e) => return Err(read_err(e)),
                };
                Ok(Versions {
                    old: head,
                    new: index_blob,
                })
            }
            Side::Unstaged => Ok(Versions {
                old: index_blob,
                new: self.worktree_as_git(&repo, path)?,
            }),
        }
    }

    /// Returns every hunk (preserving exact line endings) along with its unified patch for `path` on `side`.
    pub(crate) fn side_hunks_with_patches(
        &self,
        path: &str,
        side: Side,
    ) -> Result<Vec<(Hunk, Vec<u8>)>, Error> {
        let v = self.versions(path, side)?;
        let is_new = v.old.is_none();
        let old = v.old.unwrap_or_default();
        let new = v.new.unwrap_or_default();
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
        let full = validate_worktree_rel_path(self.root(), path)?;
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
                return Ok(Some(
                    format!("Subproject commit {}\n", head_id.detach()).into_bytes(),
                ));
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

pub(crate) fn validate_worktree_rel_path(
    root: &Path,
    path: &str,
) -> Result<std::path::PathBuf, Error> {
    use std::path::Component;
    if path.is_empty() || path.contains('\0') {
        return Err(Error::Refused("path cannot be empty".into()));
    }
    let rel = Path::new(path);
    for comp in rel.components() {
        match comp {
            Component::Normal(seg) => {
                let s = seg.to_string_lossy();
                let is_git = if cfg!(windows) {
                    let trimmed = s.trim_end_matches(['.', ' ']);
                    trimmed.eq_ignore_ascii_case(".git")
                        || trimmed.to_ascii_uppercase().starts_with("GIT~")
                } else {
                    s == ".git"
                };
                if is_git {
                    return Err(Error::Refused(format!("{path} isn't inside the work tree")));
                }
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(Error::Refused(format!(
                    "{path} isn't inside the repository"
                )));
            }
        }
    }
    let joined = root.join(rel);
    if let Ok(canon_root) = std::fs::canonicalize(root) {
        let mut probe = joined.parent().unwrap_or(root);
        while !probe.exists() {
            let Some(parent) = probe.parent() else {
                break;
            };
            probe = parent;
        }
        if probe.exists() {
            let canon_probe = std::fs::canonicalize(probe).map_err(read_err)?;
            if !canon_probe.starts_with(&canon_root) {
                return Err(Error::Refused(format!(
                    "{path} resolves outside the repository"
                )));
            }
        }
    }
    Ok(joined)
}

pub(crate) fn worktree_has_non_pointer(root: &Path, path: &str) -> bool {
    let Ok(full) = validate_worktree_rel_path(root, path) else {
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

pub(crate) fn symlink_git_bytes(target: &Path) -> Vec<u8> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        target.as_os_str().as_bytes().to_vec()
    }
    #[cfg(not(unix))]
    {
        target.to_string_lossy().replace('\\', "/").into_bytes()
    }
}

pub(crate) fn remove_worktree_path(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        #[cfg(windows)]
        Err(_) if std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) => {
            match std::fs::remove_dir(path) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                other => other,
            }
        }
        other => other,
    }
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

/// Git's C-style quoting for paths with characters a patch header can't hold raw.
pub(crate) fn quote(path: &str) -> String {
    if !path
        .chars()
        .any(|c| matches!(c, '"' | '\\' | '\t' | '\n' | '\r') || c.is_control())
    {
        return path.to_owned();
    }
    let mut out = String::from("\"");
    for c in path.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\x07' => out.push_str("\\a"),
            '\x08' => out.push_str("\\b"),
            '\x0b' => out.push_str("\\v"),
            '\x0c' => out.push_str("\\f"),
            c if c.is_control() => {
                for &b in c.encode_utf8(&mut [0; 4]).as_bytes() {
                    out.push_str(&format!("\\{b:03o}"));
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quote_escapes_control_characters() {
        assert_eq!(quote("plain/path.txt"), "plain/path.txt");
        assert_eq!(quote("a\r\n\t\"\\b"), "\"a\\r\\n\\t\\\"\\\\b\"");
        assert_eq!(quote("x\x01y"), "\"x\\001y\"");
    }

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
}
