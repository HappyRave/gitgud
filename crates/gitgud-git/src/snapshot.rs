use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;

use gix::object::tree::EntryKind;

use crate::cli::GitCli;
use crate::file_lock::FileLock;
use crate::paths::{folder_key, is_repo_path, symlink_git_bytes};
use crate::repo::EntryKind::Untracked;
use crate::repo::{Error, Repo, read_err};

const MAX_SCOPED_DIRTY: usize = 500;
const WORKTREE_SNAPSHOT_PREFIX: &str = "refs/gitgud/worktrees/";

/// The private ref that keeps the main worktree's snapshots reachable, so `git gc`
/// never prunes something an undo still needs.
pub const SNAPSHOT_REF: &str = "refs/gitgud/snapshots";

/// Snapshot ref for `repo`: [`SNAPSHOT_REF`] on the main worktree, or a dedicated ref
/// under `refs/gitgud/worktrees/` on linked worktrees so concurrent worktrees never clash.
#[must_use]
pub fn snapshot_ref(repo: &Repo) -> String {
    let gix_repo = repo.gix();
    snapshot_ref_for_dir(gix_repo.common_dir(), gix_repo.git_dir())
}

pub(crate) fn snapshot_ref_for_dir(
    common_dir: &std::path::Path,
    git_dir: &std::path::Path,
) -> String {
    if folder_key(common_dir) == folder_key(git_dir) {
        return SNAPSHOT_REF.to_owned();
    }
    let name = git_dir.file_name().unwrap_or_default().to_string_lossy();
    let encoded = encode_worktree_ref_segment(&name);
    format!("{WORKTREE_SNAPSHOT_PREFIX}{encoded}/snapshots")
}

/// The snapshot trees `ref_name` keeps: a commit each since the last sync, the older ones
/// listed by id in that sync's tree.
pub(crate) fn pinned_trees(
    gix_repo: &gix::Repository,
    ref_name: &str,
) -> Result<HashSet<String>, Error> {
    let mut trees = HashSet::new();
    let mut next = gix_repo
        .try_find_reference(ref_name)
        .map_err(read_err)?
        .and_then(|r| r.target().try_id().map(ToOwned::to_owned));
    while let Some(id) = next {
        let commit = gix_repo.find_commit(id).map_err(read_err)?;
        let tree = commit.tree().map_err(read_err)?;
        trees.insert(tree.id.to_string());
        next = commit.parent_ids().next().map(gix::Id::detach);
        if next.is_none() {
            for entry in tree.iter() {
                let entry = entry.map_err(read_err)?;
                if entry.mode().is_tree() {
                    trees.insert(entry.object_id().to_string());
                }
            }
        }
    }
    Ok(trees)
}

fn encode_worktree_ref_segment(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for &b in name.as_bytes() {
        if b.is_ascii_alphanumeric() || b == b'-' {
            out.push(b as char);
        } else {
            out.push_str(&format!("_{b:02x}"));
        }
    }
    if out.is_empty() {
        "_empty".to_owned()
    } else {
        out
    }
}

fn snapshot_lock(repo: &Repo) -> Result<FileLock, Error> {
    FileLock::acquire(
        &repo.gix().git_dir().join("gitgud").join("snapshots.lock"),
        "another gitgud is updating snapshots in this repository; try again",
    )
}

/// Records the whole work tree (tracked and untracked files, not ignored ones)
/// as a git tree, without touching the real index (spec §3.3, spike 4.8).
pub struct Snapshots {
    index: PathBuf,
}

impl Snapshots {
    pub fn for_repo(repo: &Repo) -> Self {
        Self {
            index: repo.gix().git_dir().join("gitgud").join("snapshot.index"),
        }
    }

    /// Snapshots the work tree, `ignored` files included, and returns the tree id.
    fn take(&self, repo: &Repo, git: &GitCli, ignored: &[&str]) -> Result<String, Error> {
        if let Some(dir) = self.index.parent() {
            std::fs::create_dir_all(dir).map_err(read_err)?;
        }
        // Starting from the repo's index keeps tracked files a .gitignore matches, and its
        // stat data: unchanged files aren't hashed.
        let gone = |e: &std::io::Error| e.kind() == std::io::ErrorKind::NotFound;
        match std::fs::copy(repo.gix().index_path(), &self.index) {
            Err(e) if gone(&e) => match std::fs::remove_file(&self.index) {
                Err(e) if !gone(&e) => return Err(read_err(e)),
                _ => {}
            },
            copied => drop(copied.map_err(read_err)?),
        }
        let env = [("GIT_INDEX_FILE", self.index.as_path())];
        let root = repo.root();
        git.run_env(root, &["add", "-A", "--", "."], None, &env)?;
        if !ignored.is_empty() {
            let args = [
                "--literal-pathspecs",
                "add",
                "-f",
                "--pathspec-from-file=-",
                "--pathspec-file-nul",
            ];
            git.run_env(root, &args, Some(ignored.join("\0").as_bytes()), &env)?;
        }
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
    /// the whole work tree for unborn HEAD or large dirty sets.
    ///
    /// # Errors
    /// [`Error::Command`] or [`Error::Read`] when git or tree editing fails.
    pub fn take_scoped(
        &self,
        repo: &Repo,
        git: &GitCli,
        paths: &[String],
    ) -> Result<String, Error> {
        if !paths.iter().all(|p| is_repo_path(p)) {
            return self.take(repo, git, &[]);
        }
        let gix_repo = repo.gix();
        let path_set: HashSet<&str> = paths.iter().map(String::as_str).collect();
        let Ok(head_tree) = gix_repo.head_tree() else {
            let ignored = ignored_files(repo, &path_set, &[])?;
            return self.take(repo, git, &ignored);
        };
        let head_tree_id = head_tree.id;
        if paths.is_empty() {
            return pin_tree(repo, head_tree_id);
        }
        let unique: Vec<String> = path_set.iter().map(|p| (*p).to_owned()).collect();
        let status = repo.status_covering(&unique)?;
        let mut dirty: Vec<&str> = status
            .entries
            .iter()
            .map(|e| e.path.as_str())
            .filter(|p| path_set.contains(p))
            .collect();
        let ignored = ignored_files(repo, &path_set, &dirty)?;
        dirty.extend(&ignored);
        let take_all = || {
            let edited: Vec<String> = status
                .entries
                .iter()
                .filter(|e| e.kind == Untracked || e.worktree.is_some())
                .map(|e| e.path.clone())
                .collect();
            crate::prewarm::head_start(git, repo, &edited);
            self.take(repo, git, &ignored)
        };

        if dirty.is_empty() {
            return pin_tree(repo, head_tree_id);
        }
        if dirty.len() > MAX_SCOPED_DIRTY {
            return take_all();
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
                Err(_) => return take_all(),
            };
            let head_kind = head_tree
                .lookup_entry_by_path(path)
                .ok()
                .flatten()
                .map(|e| e.mode().kind());
            if head_kind == Some(EntryKind::Commit) {
                return take_all();
            }
            let ft = meta.file_type();
            if ft.is_symlink() {
                let Ok(target) = std::fs::read_link(&abs) else {
                    return take_all();
                };
                to_symlink.push((path, symlink_git_bytes(&target)));
            } else if ft.is_file() {
                if head_kind == Some(EntryKind::Link) || path.contains(['\n', '\r', '"', '\\']) {
                    return take_all();
                }
                let kind = file_entry_kind(&meta, &head_tree, path);
                to_hash.push((path, kind));
            } else {
                return take_all();
            }
        }

        let mut hashed_oids: Vec<gix::ObjectId> = Vec::with_capacity(to_hash.len());
        if !to_hash.is_empty() {
            let paths: Vec<String> = to_hash.iter().map(|(p, _)| (*p).to_owned()).collect();
            crate::prewarm::head_start(git, repo, &paths);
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

    /// Rewrites [`snapshot_ref`] for `repo` so only trees in `kept_trees` remain reachable,
    /// allowing `git gc` to collect expired snapshot trees and commits. On the main worktree,
    /// also deletes orphaned per-worktree refs for worktrees removed from disk.
    /// Returns `true` when any snapshot ref was updated or deleted.
    ///
    /// # Errors
    /// [`Error::Command`] or [`Error::Read`] when updating git objects/refs fails.
    pub fn sync_kept(repo: &Repo, git: &GitCli, kept_trees: &[String]) -> Result<bool, Error> {
        let _lock = snapshot_lock(repo)?;
        let gix_repo = repo.gix();
        let ref_name = snapshot_ref(repo);
        let mut distinct = BTreeSet::new();
        for hex in kept_trees {
            let Ok(oid) = gix::ObjectId::from_hex(hex.as_bytes()) else {
                continue;
            };
            if gix_repo.find_tree(oid).is_ok() {
                distinct.insert(oid.to_string());
            }
        }

        let log_path = gix_repo.common_dir().join("logs").join(&ref_name);
        let existing = gix_repo
            .try_find_reference(ref_name.as_str())
            .map_err(read_err)?
            .and_then(|r| r.target().try_id().map(ToOwned::to_owned));

        let mut changed = false;
        if distinct.is_empty() {
            if existing.is_some() {
                git.run(repo.root(), &["update-ref", "-d", ref_name.as_str()], None)?;
                changed = true;
            }
            let _ = std::fs::remove_file(&log_path);
        } else {
            let mut tree_entries = String::new();
            for oid in &distinct {
                tree_entries.push_str(&format!("040000 tree {oid}\t{oid}\n"));
            }
            let root_tree = git
                .run(repo.root(), &["mktree"], Some(tree_entries.as_bytes()))?
                .trim()
                .to_owned();

            let already = existing
                .and_then(|tip| gix_repo.find_commit(tip).ok())
                .is_some_and(|commit| {
                    commit.parent_ids().next().is_none()
                        && commit.tree_id().ok().map(|id| id.to_string()).as_deref()
                            == Some(root_tree.as_str())
                });
            if !already {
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
                    &["update-ref", ref_name.as_str(), commit.as_str()],
                    None,
                )?;
                changed = true;
            }
            let _ = std::fs::remove_file(&log_path);
        }
        if ref_name == SNAPSHOT_REF {
            changed |= prune_gone_worktree_refs(repo, git)?;
        }
        Ok(changed)
    }
}

/// Those of `paths` that are here as ignored files: a checkout overwrites them without
/// asking, and no status lists them.
fn ignored_files<'a>(
    repo: &Repo,
    paths: &HashSet<&'a str>,
    dirty: &[&str],
) -> Result<Vec<&'a str>, Error> {
    let index = repo.cached_index()?;
    let dirty: HashSet<&str> = dirty.iter().copied().collect();
    let found: Vec<&str> = paths
        .iter()
        .copied()
        .filter(|p| !dirty.contains(p) && index.entry_by_path((*p).into()).is_none())
        .filter(|p| std::fs::symlink_metadata(repo.root().join(p)).is_ok_and(|meta| !meta.is_dir()))
        .collect();
    if found.is_empty() {
        return Ok(found);
    }
    // A rename that only changes case: where the disk ignores case, that's the tracked file.
    let mut spellings: HashMap<String, usize> = HashMap::new();
    for path in paths {
        *spellings.entry(path.to_lowercase()).or_default() += 1;
    }
    Ok(found
        .into_iter()
        .filter(|p| spellings[&p.to_lowercase()] == 1)
        .collect())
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

fn prune_gone_worktree_refs(repo: &Repo, git: &GitCli) -> Result<bool, Error> {
    let gix_repo = repo.gix();
    let common_dir = gix_repo.common_dir();
    let worktrees_dir = common_dir.join("worktrees");
    let mut live = HashSet::new();
    if worktrees_dir.is_dir() {
        for entry in std::fs::read_dir(&worktrees_dir).map_err(read_err)? {
            let entry = entry.map_err(read_err)?;
            if entry.path().is_dir() {
                live.insert(encode_worktree_ref_segment(
                    &entry.file_name().to_string_lossy(),
                ));
            }
        }
    }
    let out = git.run(
        repo.root(),
        &[
            "for-each-ref",
            "--format=%(refname)",
            WORKTREE_SNAPSHOT_PREFIX,
        ],
        None,
    )?;
    let mut removed = false;
    for full in out.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let Some(rest) = full.strip_prefix(WORKTREE_SNAPSHOT_PREFIX) else {
            continue;
        };
        let Some(segment) = rest.strip_suffix("/snapshots") else {
            continue;
        };
        if !live.contains(segment) {
            git.run(repo.root(), &["update-ref", "-d", full], None)?;
            let _ = std::fs::remove_file(common_dir.join("logs").join(full));
            removed = true;
        }
    }
    Ok(removed)
}

fn pin_tree(repo: &Repo, tree: gix::ObjectId) -> Result<String, Error> {
    let _lock = snapshot_lock(repo)?;
    let gix_repo = repo.gix();
    let ref_name = snapshot_ref(repo);
    let tree_hex = tree.to_string();
    for attempt in 0..3 {
        let previous = gix_repo
            .try_find_reference(ref_name.as_str())
            .map_err(read_err)?
            .and_then(|r| r.target().try_id().map(ToOwned::to_owned));
        if let Some(prev_id) = previous
            && let Ok(commit) = gix_repo.find_commit(prev_id)
            && commit.tree_id().is_ok_and(|id| id.detach() == tree)
        {
            return Ok(tree_hex);
        }
        let time = format!("{} +0000", crate::clock::now_secs());
        let sig = gix::actor::SignatureRef {
            name: "gitgud".into(),
            email: "snapshots@gitgud.invalid".into(),
            time: &time,
        };
        match gix_repo.commit_as(
            sig,
            sig,
            ref_name.as_str(),
            "gitgud snapshot",
            tree,
            previous,
        ) {
            Ok(_) => return Ok(tree_hex),
            Err(_) if attempt < 2 => {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(e) => return Err(read_err(e)),
        }
    }
    Ok(tree_hex)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linked_worktree_snapshots_are_isolated_and_pruned_when_removed() {
        let main = crate::testing::TestRepo::init();
        main.write("a.txt", "v1\n").commit_all("init");
        let wt_parent = tempfile::tempdir().unwrap();
        let wt_dir = wt_parent.path().join("wt1");
        main.git(&["worktree", "add", "-b", "wt1", wt_dir.to_str().unwrap()]);
        std::fs::write(wt_dir.join("a.txt"), "wt edit\n").unwrap();

        let main_repo = crate::repo::open(main.path()).unwrap();
        let wt_repo = crate::repo::open(&wt_dir).unwrap();
        let git = crate::testing::cli();

        assert_eq!(snapshot_ref(&main_repo), SNAPSHOT_REF);
        let wt_ref = snapshot_ref(&wt_repo);
        assert!(wt_ref.starts_with(WORKTREE_SNAPSHOT_PREFIX), "{wt_ref}");

        let tree = Snapshots::for_repo(&wt_repo)
            .take_scoped(&wt_repo, &git, &["a.txt".to_owned()])
            .unwrap();
        assert!(
            wt_repo
                .gix()
                .try_find_reference(wt_ref.as_str())
                .unwrap()
                .is_some()
        );

        crate::oplog::OpLog::for_repo(&main_repo)
            .prune_now(&main_repo, &git, 0, 0)
            .unwrap();
        assert!(
            wt_repo
                .gix()
                .try_find_reference(wt_ref.as_str())
                .unwrap()
                .is_some(),
            "main prune must keep live linked worktree snapshot ref"
        );
        assert!(
            main_repo
                .gix()
                .find_tree(gix::ObjectId::from_hex(tree.as_bytes()).unwrap())
                .is_ok()
        );

        main.git(&["worktree", "remove", "--force", wt_dir.to_str().unwrap()]);
        crate::oplog::OpLog::for_repo(&main_repo)
            .prune_now(&main_repo, &git, 0, 0)
            .unwrap();
        assert!(
            main_repo
                .gix()
                .try_find_reference(wt_ref.as_str())
                .unwrap()
                .is_none(),
            "removed worktree snapshot ref should be pruned"
        );
    }
}
