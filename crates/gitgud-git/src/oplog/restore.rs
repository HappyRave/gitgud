use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use super::state::{HeadState, State, branch_tip, head_state, tip_in};
use crate::atomic_file::rename_with_retry;
use crate::cli::GitCli;
use crate::diff::file_change;
use crate::paths::{remove_worktree_path, work_tree_path};
use crate::repo::{Error, Repo, read_err};
use crate::snapshot::Snapshots;

/// The blob `path` has in snapshot `tree`, `None` when the file wasn't there.
pub(super) fn blob_in(repo: &Repo, tree: &str, path: &str) -> Result<Option<String>, Error> {
    Ok(entry_in(repo, tree, path)?.map(|(id, _)| id))
}

/// Caches parsed `gix::Tree` objects across repeated path lookups in one op.
pub(super) struct TreeCache<'r> {
    gix: &'r gix::Repository,
    trees: HashMap<gix::ObjectId, gix::Tree<'r>>,
}

impl<'r> TreeCache<'r> {
    pub(super) fn new(gix: &'r gix::Repository) -> Self {
        Self {
            gix,
            trees: HashMap::new(),
        }
    }

    pub(super) fn entry_in(
        &mut self,
        tree_hex: &str,
        path: &str,
    ) -> Result<Option<(String, u16)>, Error> {
        let id = gix::ObjectId::from_hex(tree_hex.as_bytes()).map_err(read_err)?;
        let tree = match self.trees.entry(id) {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(e) => {
                e.insert(self.gix.find_tree(id).map_err(read_err)?)
            }
        };
        Ok(tree
            .lookup_entry_by_path(path)
            .map_err(read_err)?
            .map(|e| (e.object_id().to_string(), e.mode().value())))
    }
}

/// The blob id and file mode of `path` in `tree`.
pub(super) fn entry_in(
    repo: &Repo,
    tree: &str,
    path: &str,
) -> Result<Option<(String, u16)>, Error> {
    let gix = repo.gix();
    TreeCache::new(&gix).entry_in(tree, path)
}

/// What gitgud's `index.lock` holds until the new index goes in: git's own never has it.
const OURS: &[u8] = b"gitgud";

/// git's own `.git/index.lock`, held while an undo or redo moves anything, so a
/// git running at the same time fails instead of racing us. Dropped without
/// [`IndexLock::commit`], it leaves the index as it was.
pub(super) struct IndexLock {
    lock: PathBuf,
    index: PathBuf,
    file: Option<fs::File>,
    /// `index.lock` is still ours to remove.
    held: bool,
}

impl IndexLock {
    pub(super) fn take(git_dir: &Path) -> Result<Self, Error> {
        let lock = git_dir.join("index.lock");
        // Left by a gitgud that died: one alive would hold the op log's own lock.
        if fs::read(&lock).is_ok_and(|bytes| bytes == OURS) {
            fs::remove_file(&lock).map_err(read_err)?;
        }
        let file = match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&lock)
            .and_then(|mut f| f.write_all(OURS).map(|()| f))
        {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                return Err(Error::Refused(
                    "another git process is using the index (.git/index.lock exists)".into(),
                ));
            }
            Err(e) => return Err(read_err(e)),
        };
        Ok(Self {
            lock,
            index: git_dir.join("index"),
            file: Some(file),
            held: true,
        })
    }

    /// Replaces the index with `bytes`, or deletes it for `None`.
    /// Keeps `OURS` in `index.lock` until `Drop` unlinks it so a crash stays recoverable.
    pub(super) fn commit(mut self, bytes: Option<&[u8]>) -> Result<(), Error> {
        let Some(file) = self.file.take() else {
            return Err(Error::Read("index lock committed twice".into()));
        };
        drop(file);
        match bytes {
            Some(bytes) => {
                let tmp = self
                    .index
                    .with_file_name(format!("index.gitgud-tmp-{}", std::process::id()));
                let _ = fs::remove_file(&tmp);
                let written = fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&tmp)
                    .and_then(|mut f| {
                        f.write_all(bytes)?;
                        f.sync_all()
                    })
                    .and_then(|()| rename_with_retry(&tmp, &self.index));
                if written.is_err() {
                    let _ = fs::remove_file(&tmp);
                }
                written.map_err(read_err)
            }
            None => match fs::remove_file(&self.index) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(read_err(e)),
                _ => Ok(()),
            },
        }
    }
}

impl Drop for IndexLock {
    fn drop(&mut self) {
        self.file = None;
        if !self.held {
            return;
        }
        match fs::remove_file(&self.lock) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                eprintln!("gitgud: cannot remove {}: {e}", self.lock.display());
            }
            _ => {}
        }
    }
}

/// Moves the refs to where `to` has them, or leaves them where `from` does.
pub(super) fn move_refs(
    repo: &Repo,
    git: &GitCli,
    from: &State,
    to: &State,
    moved: &[String],
    stash_moved: bool,
    message: &str,
) -> Result<(), Error> {
    place_refs(repo, git, to, moved, stash_moved, message).inspect_err(|_| {
        if let Err(e) = place_refs(repo, git, from, moved, stash_moved, message) {
            eprintln!("gitgud: can't move the refs back: {e}");
        }
    })
}

/// Moves HEAD's branch, the rebased branch, every branch the entry moved and the
/// stash to where `to` has them, through `update-ref` transactions, then HEAD itself.
pub(super) fn place_refs(
    repo: &Repo,
    git: &GitCli,
    to: &State,
    moved: &[String],
    stash_moved: bool,
    message: &str,
) -> Result<(), Error> {
    let mut tx = RefTransaction::default();
    let here = head_state(repo)?;
    let mut switch_to = None;
    let mut detach_at = None;
    match &to.head {
        HeadState::Branch { name, tip } => {
            let now = match &here {
                HeadState::Branch { name: n, tip } if n == name => tip.clone(),
                _ => branch_tip(repo, name)?,
            };
            tx.set(name, tip.as_deref(), now.as_deref(), false);
            if !matches!(&here, HeadState::Branch { name: n, .. } if n == name) {
                switch_to = Some(name);
            }
        }
        HeadState::Detached { id } => match &here {
            HeadState::Detached { id: now } => tx.set("HEAD", Some(id), Some(now), true),
            // git refuses to detach HEAD in the transaction that moves its branch.
            HeadState::Branch { .. } => detach_at = Some(id),
        },
    }
    if let Some((name, Some(tip))) = &to.rebasing {
        let now = branch_tip(repo, name)?;
        tx.set(name, Some(tip), now.as_deref(), false);
    }
    for name in moved {
        let now = branch_tip(repo, name)?;
        tx.set(name, tip_in(to, name), now.as_deref(), false);
    }
    if stash_moved {
        let now = branch_tip(repo, "refs/stash")?;
        tx.set("refs/stash", to.stash_ref.as_deref(), now.as_deref(), true);
    }
    for stdin in tx.into_stdins() {
        git.run(
            repo.root(),
            &["update-ref", "-m", message, "--stdin"],
            Some(stdin.as_bytes()),
        )?;
    }
    if let Some(name) = switch_to {
        git.run(
            repo.root(),
            &["symbolic-ref", "-m", message, "HEAD", name],
            None,
        )?;
    }
    if let Some(id) = detach_at {
        git.run(
            repo.root(),
            &["update-ref", "--no-deref", "-m", message, "HEAD", id],
            None,
        )?;
    }
    Ok(())
}

/// `git update-ref --stdin` commands, each ref at most once (the first wins).
#[derive(Default)]
struct RefTransaction {
    deletes: String,
    deref_lines: String,
    no_deref_lines: String,
    queued: HashSet<String>,
    deleted: Vec<String>,
    created: Vec<String>,
}

impl RefTransaction {
    /// Moves `name` from `now` to `target` (`None`: absent), checking `now`.
    fn set(&mut self, name: &str, target: Option<&str>, now: Option<&str>, no_deref: bool) {
        if target == now || !self.queued.insert(name.to_owned()) {
            return;
        }
        let line = match (target, now) {
            (Some(t), Some(n)) => format!("update {name} {t} {n}\n"),
            (Some(t), None) => {
                self.created.push(name.to_owned());
                format!("create {name} {t}\n")
            }
            (None, Some(n)) => format!("delete {name} {n}\n"),
            (None, None) => return,
        };
        if target.is_none() && !no_deref {
            self.deleted.push(name.to_owned());
            self.deletes.push_str(&line);
        } else if no_deref {
            self.no_deref_lines.push_str(&line);
        } else {
            self.deref_lines.push_str(&line);
        }
    }

    /// One transaction, or two when a new ref needs a deleted one out of its way first:
    /// `a` and `a/b` can't both exist, not even within one.
    fn into_stdins(self) -> Vec<String> {
        let inside = |a: &str, b: &str| a.strip_prefix(b).is_some_and(|rest| rest.starts_with('/'));
        let in_the_way = self.created.iter().any(|new| {
            self.deleted
                .iter()
                .any(|old| inside(new, old) || inside(old, new))
        });
        let mut rest = self.deref_lines;
        if !self.no_deref_lines.is_empty() {
            rest.push_str("option no-deref\n");
            rest.push_str(&self.no_deref_lines);
        }
        let mut stdins = if in_the_way {
            vec![self.deletes, rest]
        } else {
            vec![self.deletes + &rest]
        };
        stdins.retain(|stdin| !stdin.is_empty());
        stdins
    }
}

/// Puts `.git/logs/refs/stash` back, so the stash list matches `to`.
pub(super) fn restore_stash_log(repo: &Repo, to: &State) -> Result<(), Error> {
    let log_path = repo.gix().common_dir().join("logs/refs/stash");
    match &to.stash_log {
        Some(log) => {
            crate::atomic_file::write_atomic(&log_path, log.as_bytes(), true).map_err(read_err)
        }
        None => match fs::remove_file(&log_path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(read_err(e)),
            _ => Ok(()),
        },
    }
}

/// Those of `paths` that differ between the snapshots `now` and `target`.
pub(super) fn changed(
    repo: &Repo,
    paths: &[String],
    now: &str,
    target: &str,
) -> Result<Vec<String>, Error> {
    if paths.is_empty() || now == target {
        return Ok(Vec::new());
    }
    let gix = repo.gix();
    let tree = |hex: &str| {
        let id = gix::ObjectId::from_hex(hex.as_bytes()).map_err(read_err)?;
        gix.find_tree(id).map_err(read_err)
    };
    let options = gix::diff::Options::default().with_rewrites(None);
    let changes = gix
        .diff_tree_to_tree(&tree(now)?, &tree(target)?, options)
        .map_err(read_err)?;
    let differ: HashSet<String> = changes
        .iter()
        .filter_map(file_change)
        .map(|change| change.path)
        .collect();
    Ok(paths
        .iter()
        .filter(|path| differ.contains(*path))
        .cloned()
        .collect())
}

/// As [`restore_files`], leaving alone the files that already match `tree`.
pub(super) fn put_back(
    repo: &Repo,
    git: &GitCli,
    tree: &str,
    paths: &[String],
) -> Result<(), Error> {
    let now = Snapshots::for_repo(repo).take_scoped(repo, git, paths)?;
    restore_files(repo, git, tree, &changed(repo, paths, &now, tree)?)
}

/// Puts `paths` in the work tree back as snapshot `tree` had them: rewritten
/// through git (so eol and filters apply), or deleted where the tree has none.
pub(super) fn restore_files(
    repo: &Repo,
    git: &GitCli,
    tree: &str,
    paths: &[String],
) -> Result<(), Error> {
    let mut validated: Vec<(&str, PathBuf)> = Vec::with_capacity(paths.len());
    for path in paths {
        validated.push((path.as_str(), work_tree_path(repo.root(), path)?));
    }
    let gix = repo.gix();
    let mut cache = TreeCache::new(&gix);
    let mut present = Vec::new();
    for (path, full) in validated {
        match cache.entry_in(tree, path)? {
            Some((_, 0o160_000)) => {}
            Some(_) => {
                remove_type_conflicts(repo.root(), &full).map_err(read_err)?;
                present.push(path);
            }
            None => {
                remove_worktree_path(&full).map_err(read_err)?;
            }
        }
    }
    let source = format!("--source={tree}");
    repo.with_paths(git, &["restore", &source, "--worktree"], &present)
}

fn remove_type_conflicts(root: &Path, full: &Path) -> std::io::Result<()> {
    if let Ok(meta) = fs::symlink_metadata(full)
        && meta.file_type().is_dir()
    {
        remove_worktree_path(full)?;
    }
    if let Some(parent) = full.parent() {
        let mut cur = parent;
        while cur != root && cur.starts_with(root) {
            if let Ok(meta) = fs::symlink_metadata(cur)
                && !meta.file_type().is_dir()
            {
                remove_worktree_path(cur)?;
            }
            let Some(next) = cur.parent() else { break };
            cur = next;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restore_files_refuses_paths_outside_work_tree() {
        let outside_dir = tempfile::tempdir().unwrap();
        let outside_file = outside_dir.path().join("keep.txt");
        std::fs::write(&outside_file, "precious").unwrap();

        let repo = crate::testing::TestRepo::init();
        repo.write("a.txt", "a\n").commit_all("init");
        let head = repo.git(&["rev-parse", "HEAD^{tree}"]).trim().to_owned();
        let opened = crate::repo::open(repo.path()).unwrap();
        let git = crate::testing::cli();

        for bad in [
            "../outside.txt".to_owned(),
            ".git/config".to_owned(),
            outside_file.to_string_lossy().into_owned(),
        ] {
            let err = restore_files(&opened, &git, &head, std::slice::from_ref(&bad)).unwrap_err();
            assert!(matches!(err, Error::Refused(_)), "{bad}: {err:?}");
        }
        assert!(outside_file.exists());
        assert!(repo.path().join(".git/config").exists());
    }
}
