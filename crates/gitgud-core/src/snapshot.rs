use std::collections::{BTreeSet, HashSet};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use gix::object::tree::EntryKind;

use crate::cli::GitCli;
use crate::repo::{Error, Repo, read_err};
use crate::worktree::symlink_git_bytes;

const MAX_SCOPED_DIRTY: usize = 500;

/// The private ref that keeps every snapshot's content reachable, so `git gc`
/// never prunes something an undo still needs.
pub const SNAPSHOT_REF: &str = "refs/gitgud/snapshots";

/// Records the whole work tree (tracked and untracked files, not ignored ones)
/// as a git tree, without touching the real index (spec §3.3, spike 4.8).
///
/// A persistent snapshot index keeps stat data between snapshots, so files that
/// were only touched (a Unity reimport) aren't hashed again.
pub struct Snapshots {
    index: PathBuf,
}

impl Snapshots {
    pub fn for_repo(repo: &Repo) -> Self {
        Self {
            index: repo.gix().git_dir().join("gitgud").join("snapshot.index"),
        }
    }

    /// Snapshots the work tree and returns the tree id.
    ///
    /// # Errors
    /// [`Error::Command`] when a git step fails.
    pub fn take(&self, repo: &Repo, git: &GitCli) -> Result<String, Error> {
        if let Some(dir) = self.index.parent() {
            std::fs::create_dir_all(dir).map_err(crate::repo::read_err)?;
        }
        let env = [("GIT_INDEX_FILE", self.index.as_path())];
        let root = repo.root();
        git.run_env(root, &["add", "-A", "--", "."], None, &env)?;
        let tree = git
            .run_env(root, &["write-tree"], None, &env)?
            .trim()
            .to_owned();
        let tree_oid = gix::ObjectId::from_hex(tree.as_bytes()).map_err(read_err)?;
        pin_tree(repo, tree_oid)
    }

    /// Snapshots `paths` quickly for destructive actions (`pull`, `checkout`,
    /// `discard`, ...): reuses `HEAD^{tree}` when none of `paths` differ from HEAD,
    /// or patches only the dirty paths onto `HEAD^{tree}` in-process, falling back to
    /// [`Snapshots::take`] for unborn HEAD, full-tree ops (`paths` empty), or large
    /// dirty sets.
    ///
    /// # Errors
    /// [`Error::Command`] or [`Error::Read`] when git or tree editing fails.
    pub fn take_scoped(
        &self,
        repo: &Repo,
        git: &GitCli,
        paths: &[String],
    ) -> Result<String, Error> {
        if paths.is_empty() || !paths.iter().all(|p| is_safe_repo_path(p)) {
            return self.take(repo, git);
        }
        let gix_repo = repo.gix();
        let Ok(head_tree) = gix_repo.head_tree() else {
            return self.take(repo, git);
        };
        let head_tree_id = head_tree.id;

        let path_set: HashSet<&str> = paths.iter().map(String::as_str).collect();
        let status = if path_set.len() <= 64 {
            let unique: Vec<String> = path_set.iter().map(|p| (*p).to_owned()).collect();
            repo.status_of(&unique)?
        } else {
            repo.status()?
        };
        let dirty: Vec<&str> = status
            .entries
            .iter()
            .map(|e| e.path.as_str())
            .filter(|p| path_set.contains(p))
            .collect();

        if dirty.is_empty() {
            return pin_tree(repo, head_tree_id);
        }
        if dirty.len() > MAX_SCOPED_DIRTY {
            return self.take(repo, git);
        }

        let mut to_remove: Vec<&str> = Vec::new();
        let mut to_symlink: Vec<(&str, Vec<u8>)> = Vec::new();
        let mut to_hash: Vec<(&str, EntryKind)> = Vec::new();
        for path in dirty {
            let abs = repo.root().join(path);
            let meta = match std::fs::symlink_metadata(&abs) {
                Ok(m) => m,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    to_remove.push(path);
                    continue;
                }
                Err(_) => return self.take(repo, git),
            };
            let ft = meta.file_type();
            if ft.is_symlink() {
                let Ok(target) = std::fs::read_link(&abs) else {
                    return self.take(repo, git);
                };
                to_symlink.push((path, symlink_git_bytes(&target)));
            } else if ft.is_file() {
                if path.contains(['\n', '\r', '"']) {
                    return self.take(repo, git);
                }
                let kind = file_entry_kind(&meta, &head_tree, path);
                to_hash.push((path, kind));
            } else {
                return self.take(repo, git);
            }
        }

        let mut hashed_oids: Vec<gix::ObjectId> = Vec::with_capacity(to_hash.len());
        if !to_hash.is_empty() {
            let mut stdin = String::new();
            for (path, _) in &to_hash {
                stdin.push_str(path);
                stdin.push('\n');
            }
            let out = git.run(
                repo.root(),
                &["hash-object", "-w", "--stdin-paths"],
                Some(stdin.as_bytes()),
            )?;
            for line in out.lines().map(str::trim).filter(|l| !l.is_empty()) {
                let oid = gix::ObjectId::from_hex(line.as_bytes()).map_err(read_err)?;
                hashed_oids.push(oid);
            }
            if hashed_oids.len() != to_hash.len() {
                return Err(Error::Read(format!(
                    "git hash-object returned {} ids for {} paths",
                    hashed_oids.len(),
                    to_hash.len()
                )));
            }
        }

        let mut editor = gix_repo.edit_tree(head_tree_id).map_err(read_err)?;
        for path in to_remove {
            editor.remove(path).map_err(read_err)?;
        }
        for (path, bytes) in to_symlink {
            let id = gix_repo.write_blob(bytes).map_err(read_err)?.detach();
            editor.upsert(path, EntryKind::Link, id).map_err(read_err)?;
        }
        for ((path, kind), oid) in to_hash.into_iter().zip(hashed_oids) {
            editor.upsert(path, kind, oid).map_err(read_err)?;
        }
        let tree_id = editor.write().map_err(read_err)?.detach();
        pin_tree(repo, tree_id)
    }

    /// Rewrites [`SNAPSHOT_REF`] so only trees in `kept_trees` (across all worktrees)
    /// remain reachable, allowing `git gc` to collect expired snapshot trees and commits.
    /// Returns `true` when [`SNAPSHOT_REF`] was updated or deleted.
    ///
    /// # Errors
    /// [`Error::Command`] or [`Error::Read`] when updating git objects/refs fails.
    pub fn sync_kept(repo: &Repo, git: &GitCli, kept_trees: &[String]) -> Result<bool, Error> {
        let gix_repo = repo.gix();
        let current_git_dir = worktree_key(gix_repo.git_dir());
        let mut all_kept = kept_trees.to_vec();
        let common_dir = gix_repo.common_dir();
        if worktree_key(common_dir) != current_git_dir {
            all_kept.extend(crate::oplog::snapshot_trees_in_log(
                &common_dir.join("gitgud").join("oplog").join("log.json"),
            )?);
        }
        let worktrees_dir = common_dir.join("worktrees");
        if worktrees_dir.is_dir() {
            for entry in std::fs::read_dir(&worktrees_dir).map_err(read_err)? {
                let entry = entry.map_err(read_err)?;
                let dir = entry.path();
                if dir.is_dir() && worktree_key(&dir) != current_git_dir {
                    all_kept.extend(crate::oplog::snapshot_trees_in_log(
                        &dir.join("gitgud").join("oplog").join("log.json"),
                    )?);
                }
            }
        }

        let mut distinct = BTreeSet::new();
        for hex in &all_kept {
            let Ok(oid) = gix::ObjectId::from_hex(hex.as_bytes()) else {
                continue;
            };
            if gix_repo.find_tree(oid).is_ok() {
                distinct.insert(oid.to_string());
            }
        }

        let log_path = gix_repo.common_dir().join("logs").join(SNAPSHOT_REF);
        let existing = gix_repo
            .try_find_reference(SNAPSHOT_REF)
            .map_err(read_err)?
            .and_then(|r| r.target().try_id().map(ToOwned::to_owned));

        if distinct.is_empty() {
            let Some(_) = existing else {
                let _ = std::fs::remove_file(&log_path);
                return Ok(false);
            };
            git.run(repo.root(), &["update-ref", "-d", SNAPSHOT_REF], None)?;
            let _ = std::fs::remove_file(&log_path);
            return Ok(true);
        }

        let mut tree_entries = String::new();
        for oid in &distinct {
            tree_entries.push_str(&format!("040000 tree {oid}\t{oid}\n"));
        }
        let root_tree = git
            .run(repo.root(), &["mktree"], Some(tree_entries.as_bytes()))?
            .trim()
            .to_owned();

        if let Some(tip) = existing
            && let Ok(commit) = gix_repo.find_commit(tip)
            && commit.parent_ids().next().is_none()
            && commit.tree_id().ok().map(|id| id.to_string()).as_deref() == Some(root_tree.as_str())
        {
            let _ = std::fs::remove_file(&log_path);
            return Ok(false);
        }

        let commit = git
            .run(
                repo.root(),
                &[
                    "-c",
                    "user.name=gitgud",
                    "-c",
                    "user.email=snapshots@gitgud.invalid",
                    "commit-tree",
                    root_tree.as_str(),
                    "-m",
                    "gitgud snapshots",
                ],
                None,
            )?
            .trim()
            .to_owned();
        git.run(
            repo.root(),
            &["update-ref", SNAPSHOT_REF, commit.as_str()],
            None,
        )?;
        let _ = std::fs::remove_file(&log_path);
        Ok(true)
    }
}

fn is_safe_repo_path(path: &str) -> bool {
    if path.is_empty() || path.contains('\\') || path.starts_with('/') {
        return false;
    }
    std::path::Path::new(path)
        .components()
        .all(|c| matches!(c, std::path::Component::Normal(_)))
}

fn worktree_key(path: &std::path::Path) -> PathBuf {
    let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    #[cfg(windows)]
    {
        let s = resolved.to_string_lossy();
        let trimmed = s.strip_prefix(r"\\?\").unwrap_or(&s);
        PathBuf::from(trimmed.to_lowercase())
    }
    #[cfg(not(windows))]
    {
        resolved
    }
}

fn file_entry_kind(meta: &std::fs::Metadata, head_tree: &gix::Tree<'_>, path: &str) -> EntryKind {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = head_tree;
        let _ = path;
        if meta.permissions().mode() & 0o111 != 0 {
            EntryKind::BlobExecutable
        } else {
            EntryKind::Blob
        }
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        let was_exec = head_tree
            .lookup_entry_by_path(path)
            .ok()
            .flatten()
            .is_some_and(|e| e.mode().kind() == EntryKind::BlobExecutable);
        if was_exec {
            EntryKind::BlobExecutable
        } else {
            EntryKind::Blob
        }
    }
}

fn pin_tree(repo: &Repo, tree: gix::ObjectId) -> Result<String, Error> {
    let gix_repo = repo.gix();
    let tree_hex = tree.to_string();
    for attempt in 0..3 {
        let previous = gix_repo
            .try_find_reference(SNAPSHOT_REF)
            .map_err(read_err)?
            .and_then(|r| r.target().try_id().map(ToOwned::to_owned));
        if let Some(prev_id) = previous
            && let Ok(commit) = gix_repo.find_commit(prev_id)
            && commit.tree_id().is_ok_and(|id| id.detach() == tree)
        {
            return Ok(tree_hex);
        }
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let time = format!("{secs} +0000");
        let sig = gix::actor::SignatureRef {
            name: "gitgud".into(),
            email: "snapshots@gitgud.invalid".into(),
            time: &time,
        };
        match gix_repo.commit_as(sig, sig, SNAPSHOT_REF, "gitgud snapshot", tree, previous) {
            Ok(_) => return Ok(tree_hex),
            Err(_) if attempt < 2 => {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(e) => return Err(read_err(e)),
        }
    }
    Ok(tree_hex)
}
