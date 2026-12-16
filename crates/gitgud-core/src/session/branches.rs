use std::time::Instant;

use super::history::short_ref;
use super::write::RefreshKind;
use super::{Opened, Session};
use crate::branches::CheckoutOption;
use crate::oplog::OpLog;
use crate::repo::Error;
use crate::stacks::BranchStack;
use crate::tags::TagInfo;

impl Session {
    /// Checks out local branch `name`, snapshotting the files it rewrites so
    /// Ctrl+Z switches back with them as they were.
    ///
    /// # Errors
    /// [`Error::Refused`] for an unknown branch, or git's refusal (local
    /// changes that would be overwritten); then nothing changed.
    pub fn checkout(&self, id: u32, name: &str) -> Result<Opened, Error> {
        let action = format!("Check out {name}");
        self.write_destructive_with(
            id,
            &action,
            |repo, _| repo.checkout_paths(name),
            |repo, git| repo.checkout(git, name),
        )
    }

    /// Creates branch `name` at `at` (or HEAD when `None`), optionally checking
    /// it out. Undoable with Ctrl+Z.
    ///
    /// # Errors
    /// [`Error::Command`] or [`Error::Refused`] when the branch can't be created.
    pub fn create_branch(
        &self,
        id: u32,
        name: &str,
        at: Option<&str>,
        checkout: bool,
    ) -> Result<Opened, Error> {
        let started = Instant::now();
        let trimmed = name.trim();
        let action = format!("Create branch {trimmed}");
        self.exclusive(id, &action, |open, git| {
            let paths = if checkout {
                match at {
                    Some(target) => open.repo.checkout_rev_paths(git, target)?,
                    None => Vec::new(),
                }
            } else {
                Vec::new()
            };
            let log = OpLog::for_repo(&open.repo);
            if paths.is_empty() {
                log.record(&open.repo, git, &action, || {
                    open.repo.create_branch(git, trimmed, at, checkout)
                })
            } else {
                log.record_destructive(&open.repo, git, &action, &paths, || {
                    open.repo.create_branch(git, trimmed, at, checkout)
                })
            }
        })?;
        self.record_timing(&action, started);
        self.refresh(id)
    }

    /// Renames local branch `old` to `new`; undoable with Ctrl+Z.
    ///
    /// # Errors
    /// See [`Repo::rename_branch`].
    pub fn rename_branch(&self, id: u32, old: &str, new: &str) -> Result<Opened, Error> {
        let trimmed = new.trim();
        let action = format!("Rename {old} to {trimmed}");
        self.write(id, &action, |repo, git| {
            repo.rename_branch(git, old, trimmed)
        })
    }

    /// Deletes local branch `name`; undoable with Ctrl+Z.
    ///
    /// # Errors
    /// See [`Repo::delete_branch`].
    pub fn delete_branch(&self, id: u32, name: &str, force: bool) -> Result<Opened, Error> {
        let action = format!("Delete branch {name}");
        self.write(id, &action, |repo, git| {
            repo.delete_branch(git, name, force)
        })
    }

    /// Sets or clears the upstream tracking branch of `branch`.
    ///
    /// # Errors
    /// See [`Repo::set_upstream`].
    pub fn set_upstream(
        &self,
        id: u32,
        branch: &str,
        upstream: Option<&str>,
    ) -> Result<Opened, Error> {
        self.exclusive(id, &format!("Set upstream of {branch}"), |open, git| {
            open.repo.set_upstream(git, branch, upstream)
        })?;
        self.refresh_inner(id, RefreshKind::RefsOnly, true)
    }

    /// Creates and checks out local branch `local_name` tracking `remote_branch`;
    /// undoable with Ctrl+Z.
    ///
    /// # Errors
    /// See [`Repo::checkout_remote`].
    pub fn checkout_remote(
        &self,
        id: u32,
        remote_branch: &str,
        local_name: &str,
    ) -> Result<Opened, Error> {
        let trimmed = local_name.trim();
        let action = format!("Check out {trimmed} ({remote_branch})");
        self.write_destructive_with(
            id,
            &action,
            |repo, git| repo.checkout_rev_paths(git, remote_branch),
            |repo, git| repo.checkout_remote(git, remote_branch, trimmed),
        )
    }

    /// Checks out one of [`Repo::checkout_options`]; undoable with Ctrl+Z.
    ///
    /// # Errors
    /// See [`Repo::run_checkout`].
    pub fn checkout_option(&self, id: u32, option: &CheckoutOption) -> Result<Opened, Error> {
        let (action, rev) = match option {
            CheckoutOption::Switch { branch } => return self.checkout(id, branch),
            CheckoutOption::Track { remote, local, .. } => {
                return self.checkout_remote(id, remote, local);
            }
            CheckoutOption::FastForward { branch, remote } => (
                format!("Check out {branch} and fast-forward to {remote}"),
                remote,
            ),
            CheckoutOption::Detach { commit } => (
                format!("Check out {} (detached)", short_ref(commit)),
                commit,
            ),
        };
        self.write_destructive_with(
            id,
            &action,
            |repo, git| repo.checkout_rev_paths(git, rev),
            |repo, git| repo.run_checkout(git, option),
        )
    }

    /// Stashes every change, untracked files included, then checks `option` out, as one
    /// Ctrl+Z. The stash is named "before switching to …" on the branch left.
    ///
    /// # Errors
    /// See [`Repo::run_checkout`]; the changes are then back as they were.
    pub fn stash_and_checkout(&self, id: u32, option: &CheckoutOption) -> Result<Opened, Error> {
        let (name, rev) = match option {
            CheckoutOption::Switch { branch } => (branch.clone(), branch),
            CheckoutOption::Track { remote, local, .. } => (local.clone(), remote),
            CheckoutOption::FastForward { branch, remote } => (branch.clone(), remote),
            CheckoutOption::Detach { commit } => (short_ref(commit), commit),
        };
        self.write_destructive_with(
            id,
            &format!("Stash changes and check out {name}"),
            |repo, git| {
                let mut paths = repo.stash_save_paths(true)?;
                paths.extend(repo.checkout_rev_paths(git, rev)?);
                paths.sort();
                paths.dedup();
                Ok(paths)
            },
            |repo, git| {
                repo.stash_save(git, Some(&format!("before switching to {name}")), true)?;
                repo.run_checkout(git, option)
                    .map_err(|err| match repo.stash_put_back(git) {
                        Ok(()) => err,
                        Err(pop) => Error::Refused(format!(
                            "{err}\nYour changes are still in stash@{{0}}, they couldn't be put back: {pop}"
                        )),
                    })
            },
        )
    }

    /// Lists tags in repo `id`, newest first.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Read`].
    pub fn tags(&self, id: u32) -> Result<Vec<TagInfo>, Error> {
        let open = self.get(id)?;
        open.repo.tags()
    }

    /// Creates a lightweight or annotated tag in repo `id` and refreshes the open view.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Refused`], or [`Error::Command`].
    pub fn create_tag(
        &self,
        id: u32,
        name: &str,
        target: Option<&str>,
        message: Option<&str>,
    ) -> Result<Opened, Error> {
        self.exclusive(id, &format!("Create tag {name}"), |open, git| {
            open.repo.create_tag(git, name, target, message)
        })?;
        self.refresh(id)
    }

    /// Deletes local tag `name` in repo `id` and refreshes the open view.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Command`].
    pub fn delete_tag(&self, id: u32, name: &str) -> Result<Opened, Error> {
        self.exclusive(id, &format!("Delete tag {name}"), |open, git| {
            open.repo.delete_tag(git, name)
        })?;
        self.refresh(id)
    }

    /// Detects stacked branch chains (depth >= 2) rooted on trunk in repo `id`.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Read`].
    pub fn branch_stacks(&self, id: u32) -> Result<Vec<BranchStack>, Error> {
        let open = self.get(id)?;
        open.repo.branch_stacks()
    }

    /// Rebases a stacked branch chain ending at `top_branch` onto `onto` using `--update-refs` (undoable via Ctrl+Z).
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Refused`], or [`Error::Command`].
    pub fn restack(&self, id: u32, top_branch: &str, onto: &str) -> Result<Opened, Error> {
        let label = format!("Restack {top_branch} onto {onto}");
        self.write_destructive_with(
            id,
            &label,
            |repo, git| repo.restack_paths(git, top_branch, onto),
            |repo, git| repo.restack(git, top_branch, onto).map(drop),
        )
    }

    /// Returns the host PR / compare URL for `branch` targeting optional `base`.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Read`].
    pub fn pr_url_with_base(
        &self,
        id: u32,
        branch: &str,
        base: Option<&str>,
    ) -> Result<Option<String>, Error> {
        let open = self.get(id)?;
        open.repo.pr_url_with_base(branch, base)
    }
}
