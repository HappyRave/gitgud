use std::path::Path;
use std::time::SystemTime;

use crate::cli::GitCli;
use crate::progress::{Cancel, Progress};
use crate::repo::{Error, Repo, read_err};
use crate::task::{Meter, run_lfs_download, run_meter};
use crate::transfer::LfsDownload;

struct LfsFetchSpec<'a> {
    remote: &'a str,
    rev: &'a str,
    quiet: bool,
    planned: Option<(u64, u64)>,
}

impl Repo {
    /// `git fetch --all` (with `--prune` when `prune`), with progress and cancel.
    /// A cancelled fetch's partial pack files are removed.
    ///
    /// # Errors
    /// [`Error::Cancelled`], or [`Error::Command`] with git's message (no
    /// network, credentials refused...).
    pub fn fetch(
        &self,
        git: &GitCli,
        prune: bool,
        on_progress: &mut dyn FnMut(Progress),
        cancel: &Cancel,
    ) -> Result<(), Error> {
        self.fetch_remote(git, None, prune, on_progress, cancel)
    }

    /// Fetches `remote` (or `--all` when `None`), with progress and cancel.
    ///
    /// # Errors
    /// [`Error::Cancelled`], or [`Error::Command`] with git's message.
    pub fn fetch_remote(
        &self,
        git: &GitCli,
        remote: Option<&str>,
        prune: bool,
        on_progress: &mut dyn FnMut(Progress),
        cancel: &Cancel,
    ) -> Result<(), Error> {
        let remote = remote
            .map(|r| crate::branches::reject_option_like(r, "remote"))
            .transpose()?;
        let started = SystemTime::now();
        let mut args = vec!["-c", "maintenance.auto=false", "-c", "gc.auto=0", "fetch"];
        if prune {
            args.push("--prune");
        }
        args.push("--progress");
        if let Some(r) = remote {
            args.extend(["--end-of-options", r]);
        } else {
            args.push("--all");
        }
        let result = git.run_with_progress(self.root(), &args, on_progress, cancel);
        if matches!(result, Err(Error::Cancelled)) {
            self.remove_partial_packs(started);
        }
        result.map(drop)
    }

    /// Downloads from `remote` the LFS objects `rev`'s files need (git-lfs's
    /// `lfs.fetchinclude` / `lfs.fetchexclude` apply), several at a time, so a
    /// checkout of `rev` copies them from `.git/lfs` instead of fetching each one
    /// as it writes the file. Does nothing when `rev`'s `.gitattributes` names no
    /// LFS filter. `quiet` never asks for credentials.
    ///
    /// # Errors
    /// [`Error::Cancelled`], or [`Error::Command`] with git-lfs's message.
    pub fn fetch_lfs(
        &self,
        git: &GitCli,
        remote: &str,
        rev: &str,
        quiet: bool,
        on_progress: &mut dyn FnMut(Progress),
        cancel: &Cancel,
    ) -> Result<(), Error> {
        let remote = crate::branches::reject_option_like(remote, "remote")?;
        let rev = crate::branches::reject_option_like(rev, "revision")?;
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        if !self.uses_lfs_at(rev)? {
            return Ok(());
        }
        self.plan_and_fetch_lfs(git, remote, rev, quiet, on_progress, cancel)
    }

    /// Asks git-lfs what it would download, then downloads it.
    fn plan_and_fetch_lfs(
        &self,
        git: &GitCli,
        remote: &str,
        rev: &str,
        quiet: bool,
        on_progress: &mut dyn FnMut(Progress),
        cancel: &Cancel,
    ) -> Result<(), Error> {
        on_progress(Progress::step("Checking LFS files"));
        let planned = self.lfs_to_fetch(git, remote, rev, quiet, cancel)?;
        if planned.is_some_and(|(files, _)| files == 0) {
            return Ok(());
        }
        self.run_lfs_fetch(
            git,
            LfsFetchSpec {
                remote,
                rev,
                quiet,
                planned,
            },
            on_progress,
            cancel,
        )
    }

    /// Pull/prefetch variant of [`Repo::fetch_lfs`]: diffs `HEAD` against `rev` in-process
    /// to skip spawning `git-lfs` when zero missing LFS pointers changed, and skips
    /// `git lfs fetch --dry-run` unless `lfs.fetchinclude` or `lfs.fetchexclude` is set.
    ///
    /// # Errors
    /// [`Error::Cancelled`], or [`Error::Command`] with git-lfs's message.
    pub fn fetch_lfs_for_pull(
        &self,
        git: &GitCli,
        remote: &str,
        rev: &str,
        quiet: bool,
        on_progress: &mut dyn FnMut(Progress),
        cancel: &Cancel,
    ) -> Result<(), Error> {
        let remote = crate::branches::reject_option_like(remote, "remote")?;
        let rev = crate::branches::reject_option_like(rev, "revision")?;
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        let (files, bytes) = self.missing_lfs_between(Some("HEAD"), rev)?;
        if files == 0 {
            return Ok(());
        }
        if self.has_lfs_fetch_filters() {
            return self.plan_and_fetch_lfs(git, remote, rev, quiet, on_progress, cancel);
        }
        self.run_lfs_fetch(
            git,
            LfsFetchSpec {
                remote,
                rev,
                quiet,
                planned: Some((files, bytes)),
            },
            on_progress,
            cancel,
        )
    }

    fn has_lfs_fetch_filters(&self) -> bool {
        let repo = self.gix();
        let cfg = repo.config_snapshot();
        let non_empty = |key: &str| {
            cfg.string(key)
                .is_some_and(|v| !v.to_string().trim().is_empty())
        };
        non_empty("lfs.fetchinclude") || non_empty("lfs.fetchexclude")
    }

    /// Counts distinct unhydrated LFS pointers added or modified between `from_rev`
    /// (`None` or unborn HEAD = empty tree) and `to_rev`, returning `(files, bytes)`.
    fn missing_lfs_between(
        &self,
        from_rev: Option<&str>,
        to_rev: &str,
    ) -> Result<(u64, u64), Error> {
        use gix::object::tree::diff::ChangeDetached;

        let repo = self.gix();
        let tree_of = |rev: &str| {
            let object = repo.rev_parse_single(rev).map_err(read_err)?.object();
            let commit = object.map_err(read_err)?.peel_to_commit();
            commit.map_err(read_err)?.tree().map_err(read_err)
        };
        let new_tree = tree_of(to_rev)?;
        let old_tree = match from_rev {
            None => repo.empty_tree(),
            Some("HEAD") => crate::repo::head_tree_or_empty(&repo)?,
            Some(rev) => tree_of(rev)?,
        };
        let changes = repo
            .diff_tree_to_tree(
                &old_tree,
                &new_tree,
                gix::diff::Options::default().with_rewrites(None),
            )
            .map_err(read_err)?;
        let mut seen = std::collections::HashSet::new();
        let mut files = 0u64;
        let mut bytes = 0u64;
        for change in changes {
            let (id, entry_mode) = match change {
                ChangeDetached::Addition { id, entry_mode, .. }
                | ChangeDetached::Modification { id, entry_mode, .. } => (id, entry_mode),
                _ => continue,
            };
            if !entry_mode.is_blob() {
                continue;
            }
            if let Some((oid, size)) = crate::lfs::lfs_pointer_blob(&repo, &id)?
                && !crate::lfs::lfs_is_hydrated(self, &oid)
                && seen.insert(oid)
            {
                files += 1;
                bytes += size;
            }
        }
        Ok((files, bytes))
    }

    fn run_lfs_fetch(
        &self,
        git: &GitCli,
        spec: LfsFetchSpec<'_>,
        on_progress: &mut dyn FnMut(Progress),
        cancel: &Cancel,
    ) -> Result<(), Error> {
        let LfsFetchSpec {
            remote,
            rev,
            quiet,
            planned,
        } = spec;
        let (files, bytes) = planned.unwrap_or((0, 0));
        let args = ["lfs", "fetch", remote, rev];
        let mut cmd = git.command(self.root(), &args);
        if quiet {
            crate::cli::non_interactive(&mut cmd, self.root());
        }
        let download = LfsDownload::new(files, bytes);
        run_lfs_download(cmd, Meter::Stdout, &args, download, on_progress, cancel)
    }

    /// How many LFS files `git lfs fetch <remote> <rev>` would download, and their
    /// bytes; `None` when git-lfs can't say (no `--json` before git-lfs 3.5).
    fn lfs_to_fetch(
        &self,
        git: &GitCli,
        remote: &str,
        rev: &str,
        quiet: bool,
        cancel: &Cancel,
    ) -> Result<Option<(u64, u64)>, Error> {
        #[derive(serde::Deserialize)]
        struct DryRun {
            transfers: Vec<Transfer>,
        }
        #[derive(serde::Deserialize)]
        struct Transfer {
            size: u64,
        }
        let remote = crate::branches::reject_option_like(remote, "remote")?;
        let rev = crate::branches::reject_option_like(rev, "revision")?;
        let args = ["lfs", "fetch", "--dry-run", "--json", remote, rev];
        let mut cmd = git.command(self.root(), &args);
        if quiet {
            crate::cli::non_interactive(&mut cmd, self.root());
        }
        let out = match run_meter(cmd, Meter::Stderr, &args, &mut |_| {}, &mut || {}, cancel) {
            Ok(out) => out,
            Err(Error::Cancelled) => return Err(Error::Cancelled),
            // The real fetch reports anything that isn't an old git-lfs.
            Err(_) => return Ok(None),
        };
        let plan: DryRun = serde_json::from_str(&out).map_err(|e| {
            Error::Read(format!(
                "git lfs fetch --dry-run --json gave unreadable output: {e}"
            ))
        })?;
        let bytes = plan.transfers.iter().map(|t| t.size).sum();
        Ok(Some((plan.transfers.len() as u64, bytes)))
    }

    /// Whether `info/attributes` or any `.gitattributes` in `rev`'s tree sends any path through LFS.
    pub fn uses_lfs_at(&self, rev: &str) -> Result<bool, Error> {
        let repo = self.gix();
        if let Ok(info_attrs) = std::fs::read(repo.common_dir().join("info/attributes"))
            && crate::lfs::has_lfs_filter(&info_attrs)
        {
            return Ok(true);
        }
        let commit = repo
            .rev_parse_single(rev)
            .map_err(read_err)?
            .object()
            .map_err(read_err)?
            .peel_to_commit()
            .map_err(read_err)?;
        let root_tree = commit.tree().map_err(read_err)?;
        if let Some(root_attrs) = root_tree.find_entry(".gitattributes")
            && root_attrs.mode().is_blob()
        {
            let blob = repo.find_blob(root_attrs.object_id()).map_err(read_err)?;
            if crate::lfs::has_lfs_filter(&blob.data) {
                return Ok(true);
            }
        }
        let mut stack = vec![root_tree.id];
        while let Some(tree_id) = stack.pop() {
            let tree = repo.find_tree(tree_id).map_err(read_err)?;
            for entry in tree.iter() {
                let entry = entry.map_err(read_err)?;
                let mode = entry.mode();
                if mode.is_tree() {
                    stack.push(entry.object_id());
                } else if mode.is_blob() && entry.filename() == ".gitattributes" {
                    let blob = repo.find_blob(entry.object_id()).map_err(read_err)?;
                    if crate::lfs::has_lfs_filter(&blob.data) {
                        return Ok(true);
                    }
                }
            }
        }
        Ok(false)
    }

    /// Deletes `tmp_pack_*` files a killed fetch left, if they are from this run.
    pub fn remove_partial_packs(&self, since: SystemTime) {
        let packs = self.gix().objects.store_ref().path().join("pack");
        let Ok(dir) = std::fs::read_dir(&packs) else {
            return;
        };
        for entry in dir.flatten() {
            let name = entry.file_name();
            let fresh = entry
                .metadata()
                .and_then(|m| m.modified())
                .is_ok_and(|t| t >= since);
            if name.to_string_lossy().starts_with("tmp_pack_") && fresh {
                remove_partial_pack_file(&entry.path());
            }
        }
    }
}

fn remove_partial_pack_file(path: &Path) {
    for attempt in 0..5 {
        match std::fs::remove_file(path) {
            Ok(()) => return,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(_) if attempt < 4 => {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            Err(_) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn missing_lfs_between_counts_only_changed_unhydrated_pointers() {
        let t = crate::testing::TestRepo::init();
        let p1 = "version https://git-lfs.github.com/spec/v1\noid sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef\nsize 1200\n";
        let p2 = "version https://git-lfs.github.com/spec/v1\noid sha256:fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210\nsize 800\n";
        t.write("base.bin", p1).commit_all("base");
        t.git(&["branch", "upstream"]);
        t.git(&["checkout", "-q", "upstream"]);
        t.write("added.bin", p2)
            .write("copy.bin", p2)
            .write("plain.txt", "hello")
            .commit_all("upstream change");
        t.git(&["checkout", "-q", "main"]);

        let repo = crate::repo::open(t.path()).unwrap();
        assert_eq!(
            repo.missing_lfs_between(Some("HEAD"), "main").unwrap(),
            (0, 0)
        );
        // Same OID in two files is deduplicated to 1 object, 800 bytes.
        assert_eq!(
            repo.missing_lfs_between(Some("HEAD"), "upstream").unwrap(),
            (1, 800)
        );

        let hydrated_path = crate::lfs::lfs_object_path(
            &repo,
            "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210",
        );
        std::fs::create_dir_all(hydrated_path.parent().unwrap()).unwrap();
        std::fs::write(&hydrated_path, b"data").unwrap();
        assert_eq!(
            repo.missing_lfs_between(Some("HEAD"), "upstream").unwrap(),
            (0, 0)
        );
    }
}
