use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use super::{HeadState, State, branch_tip, head_state, tip_in};
use crate::cli::GitCli;
use crate::paths::{quote, remove_worktree_path, symlink_git_bytes};
use crate::repo::{Error, Repo, read_err};

/// The blob id each of `paths` would get in a snapshot (through git's clean
/// filters, as `add` does), `None` where the file is gone: one `hash-object`
/// for the files an undo checks, not a snapshot of the whole work tree.
pub(super) fn worktree_blobs(
    repo: &Repo,
    git: &GitCli,
    paths: &[String],
) -> Result<Vec<Option<String>>, Error> {
    let mut results: Vec<Option<String>> = vec![None; paths.len()];
    let mut file_indices = Vec::new();
    let mut file_paths = String::new();
    let hash_kind = repo.gix().object_hash();

    for (idx, path) in paths.iter().enumerate() {
        let full = repo.root().join(path);
        let Ok(meta) = fs::symlink_metadata(&full) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            let target = fs::read_link(&full).map_err(read_err)?;
            let bytes = symlink_git_bytes(&target);
            let oid = gix::objs::compute_hash(hash_kind, gix::object::Kind::Blob, &bytes)
                .map_err(read_err)?;
            results[idx] = Some(oid.to_string());
        } else if meta.is_dir() {
            if let Ok(sub) = gix::open(&full)
                && let Ok(head_id) = sub.head_id()
            {
                results[idx] = Some(head_id.detach().to_string());
            }
        } else if meta.is_file() {
            file_indices.push(idx);
            let line = if path.starts_with('"') {
                let mut quoted = quote(path);
                if !quoted.starts_with('"') {
                    quoted = format!("\"{quoted}\"");
                }
                quoted
            } else {
                quote(path)
            };
            file_paths.push_str(&line);
            file_paths.push('\n');
        }
    }

    if !file_indices.is_empty() {
        let out = git.run(
            repo.root(),
            &["hash-object", "--stdin-paths"],
            Some(file_paths.as_bytes()),
        )?;
        let mut lines = out.lines();
        for idx in file_indices {
            results[idx] = lines.next().map(str::to_owned);
        }
    }
    Ok(results)
}

/// The blob `path` has in snapshot `tree`, `None` when the file wasn't there.
pub(super) fn blob_in(repo: &Repo, tree: &str, path: &str) -> Result<Option<String>, Error> {
    Ok(entry_in(repo, tree, path)?.map(|(id, _)| id))
}

/// The blob id and file mode of `path` in `tree`.
fn entry_in(repo: &Repo, tree: &str, path: &str) -> Result<Option<(String, u16)>, Error> {
    let gix = repo.gix();
    let id = gix::ObjectId::from_hex(tree.as_bytes()).map_err(read_err)?;
    let tree = gix.find_tree(id).map_err(read_err)?;
    Ok(tree
        .lookup_entry_by_path(path)
        .map_err(read_err)?
        .map(|e| (e.object_id().to_string(), e.mode().value())))
}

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
        let file = match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&lock)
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
    pub(super) fn commit(mut self, bytes: Option<&[u8]>) -> Result<(), Error> {
        let Some(mut file) = self.file.take() else {
            return Err(Error::Read("index lock committed twice".into()));
        };
        let written = match bytes {
            Some(bytes) => file.write_all(bytes).and_then(|()| file.sync_all()),
            None => Ok(()),
        };
        drop(file);
        written.map_err(read_err)?;
        match bytes {
            Some(_) => {
                rename_with_retry(&self.lock, &self.index).map_err(read_err)?;
                // The next `index.lock` is another git's.
                self.held = false;
                Ok(())
            }
            None => match fs::remove_file(&self.index) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(read_err(e)),
                _ => Ok(()),
            },
        }
    }
}

fn rename_with_retry(from: &Path, to: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        const BACKOFF_MS: [u64; 5] = [10, 20, 40, 80, 160];
        for delay in BACKOFF_MS {
            match fs::rename(from, to) {
                Ok(()) => return Ok(()),
                Err(e)
                    if e.kind() == std::io::ErrorKind::PermissionDenied
                        || matches!(e.raw_os_error(), Some(5 | 32 | 33)) =>
                {
                    std::thread::sleep(std::time::Duration::from_millis(delay));
                }
                Err(e) => return Err(e),
            }
        }
    }
    fs::rename(from, to)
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
/// stash to where `to` has them, in one `update-ref` transaction, then HEAD itself.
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
    let stdin = tx.into_stdin();
    if !stdin.is_empty() {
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
    deref_lines: String,
    no_deref_lines: String,
    queued: HashSet<String>,
}

impl RefTransaction {
    /// Moves `name` from `now` to `target` (`None`: absent), checking `now`.
    fn set(&mut self, name: &str, target: Option<&str>, now: Option<&str>, no_deref: bool) {
        if target == now || !self.queued.insert(name.to_owned()) {
            return;
        }
        let line = match (target, now) {
            (Some(t), Some(n)) => format!("update {name} {t} {n}\n"),
            (Some(t), None) => format!("create {name} {t}\n"),
            (None, Some(n)) => format!("delete {name} {n}\n"),
            (None, None) => return,
        };
        if no_deref {
            self.no_deref_lines.push_str(&line);
        } else {
            self.deref_lines.push_str(&line);
        }
    }

    fn into_stdin(self) -> String {
        let mut out = self.deref_lines;
        if !self.no_deref_lines.is_empty() {
            out.push_str("option no-deref\n");
            out.push_str(&self.no_deref_lines);
        }
        out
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
    let mut differ = Vec::new();
    for path in paths {
        if entry_in(repo, now, path)? != entry_in(repo, target, path)? {
            differ.push(path.clone());
        }
    }
    Ok(differ)
}

/// Refuses when another program holds one of `paths` open in a way that keeps
/// git from replacing it.
#[cfg(windows)]
pub(super) fn ensure_replaceable(
    repo: &Repo,
    paths: &[String],
    verb: &str,
    action: &str,
) -> Result<(), Error> {
    use std::os::windows::fs::OpenOptionsExt;
    const DELETE: u32 = 0x0001_0000;
    const SHARING_VIOLATION: i32 = 32;

    for path in paths {
        let full = repo.root().join(path);
        let in_use = || {
            fs::OpenOptions::new()
                .access_mode(DELETE)
                .open(&full)
                .is_err_and(|e| e.raw_os_error() == Some(SHARING_VIOLATION))
        };
        // A virus scanner or an indexer lets go of a file within moments.
        let held = [20, 80, 200].into_iter().all(|delay| {
            in_use() && {
                std::thread::sleep(std::time::Duration::from_millis(delay));
                true
            }
        });
        if held && in_use() {
            return Err(Error::Refused(format!(
                "can't {verb} \"{action}\": another program is using {path}. Close it there, then try again"
            )));
        }
    }
    Ok(())
}

#[cfg(not(windows))]
pub(super) fn ensure_replaceable(_: &Repo, _: &[String], _: &str, _: &str) -> Result<(), Error> {
    Ok(())
}

/// As [`restore_files`], leaving alone the files that already match `tree`.
pub(super) fn put_back(
    repo: &Repo,
    git: &GitCli,
    tree: &str,
    paths: &[String],
) -> Result<(), Error> {
    let mut differ = Vec::new();
    for (path, now) in paths.iter().zip(worktree_blobs(repo, git, paths)?) {
        if now != blob_in(repo, tree, path)? {
            differ.push(path.clone());
        }
    }
    restore_files(repo, git, tree, &differ)
}

/// Puts `paths` in the work tree back as snapshot `tree` had them: rewritten
/// through git (so eol and filters apply), or deleted where the tree has none.
pub(super) fn restore_files(
    repo: &Repo,
    git: &GitCli,
    tree: &str,
    paths: &[String],
) -> Result<(), Error> {
    let mut present = Vec::new();
    for path in paths {
        if blob_in(repo, tree, path)?.is_some() {
            present.push(path.as_str());
        } else {
            remove_worktree_path(&repo.root().join(path)).map_err(read_err)?;
        }
    }
    if present.is_empty() {
        return Ok(());
    }
    let source = format!("--source={tree}");
    git.run(
        repo.root(),
        &[
            "--literal-pathspecs",
            "restore",
            &source,
            "--worktree",
            "--pathspec-from-file=-",
            "--pathspec-file-nul",
        ],
        Some(present.join("\0").as_bytes()),
    )
    .map(drop)
}
