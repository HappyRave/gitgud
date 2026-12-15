use std::collections::HashMap;

use gix::ObjectId;
use gix::remote::Direction;
use serde::{Deserialize, Serialize};

use crate::cli::GitCli;
use crate::repo::{Error, Repo, read_err};

/// The sidebar's branch lists (R1-A).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Branches {
    /// Sorted by name; folder grouping (`feature/…`) is the view's job.
    pub local: Vec<Branch>,
    pub remotes: Vec<Remote>,
    /// When the repo last fetched (`FETCH_HEAD`'s mtime), seconds since the Unix epoch.
    pub fetched: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Branch {
    /// Short name, e.g. `feature/login`.
    pub name: String,
    pub current: bool,
    /// Short name of the remote-tracking branch, e.g. `origin/main`.
    pub upstream: Option<String>,
    /// Commits on this branch not on its upstream.
    pub ahead: u32,
    /// Commits on its upstream not on this branch.
    pub behind: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Remote {
    pub name: String,
    /// Short names, e.g. `origin/main`, sorted; `origin/HEAD` left out.
    pub branches: Vec<String>,
}

/// One way to check out a commit double-clicked in the history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum CheckoutOption {
    /// Switch to a local branch.
    Switch { branch: String },
    /// Create `local` tracking `remote` and switch to it. `taken`: a branch of
    /// that name exists and tracks something else, so the name must be chosen.
    Track {
        remote: String,
        local: String,
        taken: bool,
    },
    /// Switch to `branch` and fast-forward it to `remote`, its upstream.
    FastForward { branch: String, remote: String },
    /// Detach HEAD at `commit`.
    Detach { commit: String },
}

/// A non-empty value that must not look like a CLI option (`-...`).
pub(crate) fn reject_option_like<'a>(val: &'a str, what: &str) -> Result<&'a str, Error> {
    let val = val.trim();
    if val.is_empty() {
        return Err(Error::Refused(format!("{what} can't be empty")));
    }
    if val.starts_with('-') {
        return Err(Error::Refused(format!(
            "a {what} name can't start with '-'"
        )));
    }
    Ok(val)
}

/// A name typed for a new branch or tag, trimmed. One starting with `-` would
/// reach git as an option (`-D main` deletes main), so it is refused.
pub(crate) fn new_ref_name<'a>(name: &'a str, what: &str) -> Result<&'a str, Error> {
    let name = name.trim();
    if name.is_empty() {
        return Err(Error::Refused(format!("{what} name can't be empty")));
    }
    if name.starts_with('-') {
        return Err(Error::Refused(format!(
            "a {what} name can't start with '-'"
        )));
    }
    Ok(name)
}

pub(crate) fn strip_remote_prefix<'a>(branch: &'a str, remote: &str) -> Option<&'a str> {
    branch
        .strip_prefix(remote)
        .and_then(|rest| rest.strip_prefix('/'))
}

impl Repo {
    /// Local branches with their upstream and ahead / behind counts, and each
    /// remote's branches.
    ///
    /// # Errors
    /// [`Error::Read`] when refs or commits can't be read.
    pub fn branches(&self) -> Result<Branches, Error> {
        let repo = self.gix();
        let current = repo.head_name().map_err(read_err)?;
        let refs = repo.references().map_err(read_err)?;

        let mut local = Vec::new();
        for r in refs.local_branches().map_err(read_err)? {
            let r = r.map_err(|e| Error::Read(e.to_string()))?;
            let Some(tip) = r.target().try_id().map(ToOwned::to_owned) else {
                continue;
            };
            let upstream = repo
                .branch_remote_tracking_ref_name(r.name(), Direction::Fetch)
                .transpose()
                .map_err(read_err)?;
            let (upstream_name, ahead, behind) = match upstream {
                Some(full) => match repo.try_find_reference(full.as_ref()).map_err(read_err)? {
                    Some(mut u) => {
                        let up = u.peel_to_id().map_err(read_err)?.detach();
                        (
                            Some(full.shorten().to_string()),
                            count_only_in(&repo, tip, up)?,
                            count_only_in(&repo, up, tip)?,
                        )
                    }
                    // Configured but never fetched: show it, with nothing to compare.
                    None => (Some(full.shorten().to_string()), 0, 0),
                },
                None => (None, 0, 0),
            };
            local.push(Branch {
                name: r.name().shorten().to_string(),
                current: current.as_ref().is_some_and(|c| c.as_ref() == r.name()),
                upstream: upstream_name,
                ahead,
                behind,
            });
        }
        local.sort_by(|a, b| a.name.cmp(&b.name));

        let mut remotes: Vec<Remote> = repo
            .remote_names()
            .into_iter()
            .map(|n| Remote {
                name: n.to_string(),
                branches: Vec::new(),
            })
            .collect();
        for r in refs.remote_branches().map_err(read_err)? {
            let r = r.map_err(|e| Error::Read(e.to_string()))?;
            if matches!(r.target(), gix::refs::TargetRef::Symbolic(_)) {
                continue;
            }
            let short = r.name().shorten().to_string();
            if let Some(remote) = remotes
                .iter_mut()
                .filter(|m| strip_remote_prefix(&short, &m.name).is_some())
                .max_by_key(|m| m.name.len())
            {
                remote.branches.push(short);
            }
        }
        for remote in &mut remotes {
            remote.branches.sort();
        }
        let fetched = std::fs::metadata(repo.git_dir().join("FETCH_HEAD"))
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .and_then(|d| i64::try_from(d.as_secs()).ok());
        Ok(Branches {
            local,
            remotes,
            fetched,
        })
    }

    /// When each branch's last commit was made, by full ref name
    /// (`refs/heads/main`, `refs/remotes/origin/main`), in seconds since the Unix epoch.
    ///
    /// # Errors
    /// [`Error::Read`] when refs or commits can't be read.
    pub fn branch_times(&self) -> Result<HashMap<String, i64>, Error> {
        let repo = self.gix();
        let refs = repo.references().map_err(read_err)?;
        let mut times = HashMap::new();
        for r in refs
            .local_branches()
            .map_err(read_err)?
            .chain(refs.remote_branches().map_err(read_err)?)
        {
            let r = r.map_err(|e| Error::Read(e.to_string()))?;
            if let Some(tip) = r.target().try_id() {
                let commit = repo.find_commit(tip.to_owned()).map_err(read_err)?;
                let time = commit.time().map_err(read_err)?.seconds;
                times.insert(r.name().as_bstr().to_string(), time);
            }
        }
        Ok(times)
    }

    /// Paths whose content differs between HEAD and branch `name`: what a
    /// checkout rewrites, so the op log can snapshot exactly those.
    ///
    /// # Errors
    /// [`Error::Read`] when `name` isn't a local branch.
    pub fn checkout_paths(&self, name: &str) -> Result<Vec<String>, Error> {
        let repo = self.gix();
        let full = format!("refs/heads/{name}");
        let mut target = repo
            .try_find_reference(full.as_str())
            .map_err(read_err)?
            .ok_or_else(|| Error::Refused(format!("there is no branch {name}")))?;
        let target_id = target.peel_to_id().map_err(read_err)?.detach();
        self.diff_head_to_oid(target_id)
    }

    /// Paths whose content differs between HEAD and revision `rev`.
    ///
    /// # Errors
    /// [`Error::Command`] when `rev` doesn't resolve to a commit.
    pub fn checkout_rev_paths(&self, git: &GitCli, rev: &str) -> Result<Vec<String>, Error> {
        let hex = self.resolve_commit(git, rev)?;
        let id = ObjectId::from_hex(hex.as_bytes()).map_err(read_err)?;
        self.diff_head_to_oid(id)
    }

    fn diff_head_to_oid(&self, target_id: ObjectId) -> Result<Vec<String>, Error> {
        let repo = self.gix();
        let target_tree = repo
            .find_commit(target_id)
            .map_err(read_err)?
            .tree()
            .map_err(read_err)?;
        let head_tree = match repo.head_tree() {
            Ok(t) => t,
            Err(_) if repo.head().map_err(read_err)?.is_unborn() => repo.empty_tree(),
            Err(e) => return Err(read_err(e)),
        };
        let changes = repo
            .diff_tree_to_tree(
                &head_tree,
                &target_tree,
                gix::diff::Options::default().with_rewrites(None),
            )
            .map_err(read_err)?;
        let mut paths: Vec<String> = changes
            .iter()
            .filter(|c| match c {
                gix::object::tree::diff::ChangeDetached::Addition { entry_mode, .. }
                | gix::object::tree::diff::ChangeDetached::Deletion { entry_mode, .. }
                | gix::object::tree::diff::ChangeDetached::Rewrite { entry_mode, .. } => {
                    !entry_mode.is_tree()
                }
                gix::object::tree::diff::ChangeDetached::Modification {
                    previous_entry_mode,
                    entry_mode,
                    ..
                } => !entry_mode.is_tree() || !previous_entry_mode.is_tree(),
            })
            .map(|c| c.location().to_string())
            .collect();
        paths.sort();
        paths.dedup();
        Ok(paths)
    }

    /// Switches to local branch `name`. Local changes travel along when they
    /// can; git refuses (and nothing changes) when they'd be overwritten.
    ///
    /// # Errors
    /// [`Error::Command`] with git's message.
    pub fn checkout(&self, git: &GitCli, name: &str) -> Result<(), Error> {
        let name = reject_option_like(name, "branch")?;
        git.run(
            self.root(),
            &["switch", "--no-guess", "--end-of-options", name],
            None,
        )
        .map(drop)
    }

    /// Creates branch `name` at `at` (or HEAD when `None`), optionally checking it out.
    ///
    /// # Errors
    /// [`Error::Refused`] for an empty name, or [`Error::Command`] with git's message.
    pub fn create_branch(
        &self,
        git: &GitCli,
        name: &str,
        at: Option<&str>,
        checkout: bool,
    ) -> Result<(), Error> {
        let name = new_ref_name(name, "branch")?;
        let target = at
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(|t| reject_option_like(t, "target"))
            .transpose()?;
        if checkout {
            let mut args = vec!["switch", "-c", name];
            if let Some(target) = target {
                args.extend(["--end-of-options", target]);
            }
            git.run(self.root(), &args, None).map(drop)
        } else {
            let mut args = vec!["branch", "--end-of-options", name];
            if let Some(target) = target {
                args.push(target);
            }
            git.run(self.root(), &args, None).map(drop)
        }
    }

    /// Renames local branch `old` to `new`.
    ///
    /// # Errors
    /// [`Error::Refused`] for an empty name, or [`Error::Command`] with git's message.
    pub fn rename_branch(&self, git: &GitCli, old: &str, new: &str) -> Result<(), Error> {
        let old = reject_option_like(old, "branch")?;
        let new = new_ref_name(new, "branch")?;
        git.run(
            self.root(),
            &["branch", "-m", "--end-of-options", old, new],
            None,
        )
        .map(drop)
    }

    /// Deletes local branch `name`, refusing to delete the current branch.
    ///
    /// # Errors
    /// [`Error::Refused`] when `name` is checked out, or [`Error::Command`] when
    /// `force` is false and the branch has unmerged commits.
    pub fn delete_branch(&self, git: &GitCli, name: &str, force: bool) -> Result<(), Error> {
        let name = reject_option_like(name, "branch")?;
        let repo = self.gix();
        if let Ok(Some(head)) = repo.head_name()
            && head.shorten() == name
        {
            return Err(Error::Refused(format!(
                "can't delete {name} while it is checked out"
            )));
        }
        let flag = if force { "-D" } else { "-d" };
        git.run(
            self.root(),
            &["branch", flag, "--end-of-options", name],
            None,
        )
        .map(drop)
    }

    /// Sets or clears the upstream tracking branch of `branch`.
    ///
    /// # Errors
    /// [`Error::Command`] with git's message.
    pub fn set_upstream(
        &self,
        git: &GitCli,
        branch: &str,
        upstream: Option<&str>,
    ) -> Result<(), Error> {
        let branch = reject_option_like(branch, "branch")?;
        match upstream {
            Some(u) => {
                let u = reject_option_like(u, "upstream")?;
                let flag = format!("--set-upstream-to={u}");
                git.run(
                    self.root(),
                    &["branch", &flag, "--end-of-options", branch],
                    None,
                )
                .map(drop)
            }
            None => git
                .run(
                    self.root(),
                    &["branch", "--unset-upstream", "--end-of-options", branch],
                    None,
                )
                .map(drop),
        }
    }

    /// Creates local branch `local_name` tracking `remote_branch` and checks it out.
    ///
    /// # Errors
    /// [`Error::Refused`] for an empty name, or [`Error::Command`] with git's message.
    pub fn checkout_remote(
        &self,
        git: &GitCli,
        remote_branch: &str,
        local_name: &str,
    ) -> Result<(), Error> {
        let local_name = new_ref_name(local_name, "branch")?;
        let remote_branch = reject_option_like(remote_branch, "remote branch")?;
        git.run(
            self.root(),
            &[
                "switch",
                "-c",
                local_name,
                "--track",
                "--end-of-options",
                remote_branch,
            ],
            None,
        )
        .map(drop)
    }

    /// The ways to check out `commit`, best first; empty when HEAD is already
    /// there. Local branches on it win; else each remote branch on it gives its
    /// local branch (switched to, fast-forwarded when only behind, created when
    /// missing); else, or when a local branch has its own commits, a detached HEAD.
    ///
    /// # Errors
    /// [`Error::Read`] when `commit` isn't a full id or refs can't be read.
    pub fn checkout_options(&self, commit: &str) -> Result<Vec<CheckoutOption>, Error> {
        let repo = self.gix();
        let target = ObjectId::from_hex(commit.as_bytes()).map_err(read_err)?;
        if repo.head_id().ok().map(gix::Id::detach) == Some(target) {
            return Ok(Vec::new());
        }
        let refs = repo.references().map_err(read_err)?;
        let mut locals = Vec::new();
        for r in refs.local_branches().map_err(read_err)? {
            let r = r.map_err(|e| Error::Read(e.to_string()))?;
            let Some(tip) = r.target().try_id().map(ToOwned::to_owned) else {
                continue;
            };
            let upstream = repo
                .branch_remote_tracking_ref_name(r.name(), Direction::Fetch)
                .transpose()
                .map_err(read_err)?
                .map(|full| full.shorten().to_string());
            locals.push((r.name().shorten().to_string(), tip, upstream));
        }
        let here: Vec<_> = locals
            .iter()
            .filter(|(_, tip, _)| *tip == target)
            .map(|(name, _, _)| CheckoutOption::Switch {
                branch: name.clone(),
            })
            .collect();
        if !here.is_empty() {
            return Ok(here);
        }

        let remote_names: Vec<String> = repo.remote_names().iter().map(|n| n.to_string()).collect();
        let mut options = Vec::new();
        let mut detach = false;
        for r in refs.remote_branches().map_err(read_err)? {
            let r = r.map_err(|e| Error::Read(e.to_string()))?;
            if r.target().try_id() != Some(target.as_ref()) {
                continue;
            }
            let remote = r.name().shorten().to_string();
            let Some(local) = remote_names
                .iter()
                .filter_map(|n| strip_remote_prefix(&remote, n).map(|local| (n.len(), local)))
                .max_by_key(|(len, _)| *len)
                .map(|(_, local)| local)
            else {
                continue;
            };
            let tracking = locals
                .iter()
                .find(|(_, _, up)| up.as_deref() == Some(remote.as_str()));
            let named = locals.iter().any(|(name, _, _)| name == local);
            options.push(match tracking {
                None => CheckoutOption::Track {
                    local: local.to_owned(),
                    taken: named,
                    remote,
                },
                Some((branch, tip, _)) if count_only_in(&repo, *tip, target)? == 0 => {
                    CheckoutOption::FastForward {
                        branch: branch.clone(),
                        remote,
                    }
                }
                Some((branch, _, _)) => {
                    detach = true;
                    CheckoutOption::Switch {
                        branch: branch.clone(),
                    }
                }
            });
        }
        if options.is_empty() || detach {
            options.push(CheckoutOption::Detach {
                commit: target.to_string(),
            });
        }
        Ok(options)
    }

    /// Runs one of [`Repo::checkout_options`].
    ///
    /// # Errors
    /// [`Error::Refused`] for a detach target that isn't a full commit id, or
    /// [`Error::Command`] with git's message.
    pub fn run_checkout(&self, git: &GitCli, option: &CheckoutOption) -> Result<(), Error> {
        match option {
            CheckoutOption::Switch { branch } => self.checkout(git, branch),
            CheckoutOption::Track { remote, local, .. } => self.checkout_remote(git, remote, local),
            CheckoutOption::FastForward { branch, remote } => {
                let remote = reject_option_like(remote, "remote branch")?;
                let current = self.gix().head_name().map_err(read_err)?;
                if current.is_none_or(|c| c.shorten() != branch.as_str()) {
                    self.checkout(git, branch)?;
                }
                git.run(
                    self.root(),
                    &["merge", "--ff-only", "--end-of-options", remote],
                    None,
                )
                .map(drop)
            }
            CheckoutOption::Detach { commit } => {
                if ObjectId::from_hex(commit.as_bytes()).is_err() {
                    return Err(Error::Refused(format!("{commit} isn't a commit id")));
                }
                git.run(self.root(), &["switch", "--detach", commit], None)
                    .map(drop)
            }
        }
    }
}

/// Commits reachable from `tip` but not from `other`.
pub(crate) fn count_only_in(
    repo: &gix::Repository,
    tip: ObjectId,
    other: ObjectId,
) -> Result<u32, Error> {
    if tip == other {
        return Ok(0);
    }
    let mut n = 0u32;
    for info in crate::repo::rev_walk_excluding(repo, tip, [other])? {
        info?;
        n += 1;
    }
    Ok(n)
}
