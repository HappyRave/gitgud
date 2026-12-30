use super::write::RefreshKind;
use super::{Opened, Session};
use crate::agent_setup::{AgentTarget, write_agent_setup};
use crate::ai;
use crate::config;
use crate::repo::Error;
use crate::repo_setup::{self, UnityRepoSetupStatus};
use crate::smart_merge::configure_smart_merge;
use crate::unity::{self, MetaIssue, UnityInfo};

impl Session {
    /// Lists configured remotes for repo `id`.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Read`].
    pub fn remote_list(&self, id: u32) -> Result<Vec<crate::remotes::RemoteInfo>, Error> {
        crate::remotes::list(self.get(id)?.repo.root())
    }

    /// Updates a remote URL (or push URL) and returns the refreshed remote list.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Command`].
    pub fn remote_set_url(
        &self,
        id: u32,
        name: &str,
        url: &str,
        push: bool,
    ) -> Result<Vec<crate::remotes::RemoteInfo>, Error> {
        let remotes = self.exclusive_no_files(id, &format!("Set URL of {name}"), |open, git| {
            crate::remotes::set_url(git, open.repo.root(), name, url, push)?;
            crate::remotes::list(open.repo.root())
        })?;
        self.refresh_inner(id, RefreshKind::RefsOnly, true)?;
        Ok(remotes)
    }

    /// Adds a remote and returns the refreshed remote list.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Command`].
    pub fn remote_add(
        &self,
        id: u32,
        name: &str,
        url: &str,
    ) -> Result<Vec<crate::remotes::RemoteInfo>, Error> {
        let remotes = self.exclusive_no_files(id, &format!("Add remote {name}"), |open, git| {
            crate::remotes::add(git, open.repo.root(), name, url)?;
            crate::remotes::list(open.repo.root())
        })?;
        self.refresh_inner(id, RefreshKind::RefsOnly, true)?;
        Ok(remotes)
    }

    /// Renames a remote and returns the refreshed remote list.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Command`].
    pub fn remote_rename(
        &self,
        id: u32,
        from: &str,
        to: &str,
    ) -> Result<Vec<crate::remotes::RemoteInfo>, Error> {
        let remotes =
            self.exclusive_no_files(id, &format!("Rename remote {from} to {to}"), |open, git| {
                crate::remotes::rename(git, open.repo.root(), from, to)?;
                crate::remotes::list(open.repo.root())
            })?;
        self.refresh_inner(id, RefreshKind::RefsOnly, true)?;
        Ok(remotes)
    }

    /// Removes a remote and returns the refreshed remote list.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Command`].
    pub fn remote_remove(
        &self,
        id: u32,
        name: &str,
    ) -> Result<Vec<crate::remotes::RemoteInfo>, Error> {
        let remotes =
            self.exclusive_no_files(id, &format!("Remove remote {name}"), |open, git| {
                crate::remotes::remove(git, open.repo.root(), name)?;
                crate::remotes::list(open.repo.root())
            })?;
        self.refresh_inner(id, RefreshKind::RefsOnly, true)?;
        Ok(remotes)
    }

    /// Reads SSH overview for git's SSH binary, optionally matching remotes of repo `id`.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Refused`] / [`Error::Command`].
    pub fn ssh_overview(&self, id: Option<u32>) -> Result<crate::ssh::SshOverview, Error> {
        let git = self.git()?;
        let targets = if let Some(id) = id {
            let remotes = crate::remotes::list(self.get(id)?.repo.root())?;
            crate::remotes::ssh_targets(&remotes)
        } else {
            Vec::new()
        };
        crate::ssh::Ssh::for_git(&git)?.overview(&targets)
    }

    /// Updates local git identity for repo `id` and refreshes if config changed.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Command`], or [`Error::Read`].
    pub fn set_repo_identity(&self, id: u32, name: &str, email: &str) -> Result<Opened, Error> {
        self.exclusive_no_files(id, "Set your name and email", |open, git| {
            config::write_identity(git, Some(open.repo.root()), name, email)
        })?;
        self.refresh(id)
    }

    /// Inspects `.git/config` health (Bitbucket LFS verify bloat and performance flags) for repo `id`.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Read`].
    pub fn repo_config_health(&self, id: u32) -> Result<config::RepoConfigHealth, Error> {
        let open = self.get(id)?;
        config::inspect_repo_config_health(&open.repo)
    }

    /// Cleans stale Bitbucket LFS verify sections from `.git/config` and optionally sets
    /// `lfs.<host>.access = basic` to stop future bloat.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Refused`], [`Error::Command`], or [`Error::Read`].
    pub fn clean_repo_config(
        &self,
        id: u32,
        set_bitbucket_access: bool,
    ) -> Result<config::RepoConfigHealth, Error> {
        let health = self.exclusive_no_files(id, "Clean repo config", |open, git| {
            config::clean_stale_lfs_verify_config(&open.repo, git, set_bitbucket_access)
        })?;
        self.refresh_inner(id, RefreshKind::RefsOnly, true)?;
        Ok(health)
    }

    /// Applies or clears local large-repository git optimizations (`feature.manyFiles`
    /// and `core.fsmonitor`) for repo `id`.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Command`], or [`Error::Read`].
    pub fn optimize_repo_git_config(
        &self,
        id: u32,
        many_files: Option<bool>,
        fsmonitor: Option<bool>,
    ) -> Result<config::RepoConfigHealth, Error> {
        let health = self.exclusive_no_files(id, "Optimize git config", |open, git| {
            config::optimize_repo_git_config(&open.repo, git, many_files, fsmonitor)
        })?;
        self.refresh_inner(id, RefreshKind::RefsOnly, true)?;
        Ok(health)
    }

    /// Detects Unity project info and Smart Merge configuration for repo `id`.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Command`].
    pub fn unity_info(&self, id: u32) -> Result<UnityInfo, Error> {
        let open = self.get(id)?;
        unity::detect_unity(&*self.git()?, &open.repo)
    }

    /// Configures Unity Smart Merge in local `.git/config` and `.git/info/attributes` only.
    ///
    /// # Errors
    /// See [`configure_smart_merge`].
    pub(super) fn unity_configure_smart_merge(
        &self,
        id: u32,
        tool_path: Option<&str>,
    ) -> Result<UnityInfo, Error> {
        let info = self.exclusive_no_files(id, "Set up Unity Smart Merge", |open, git| {
            configure_smart_merge(git, &open.repo, tool_path)
        })?;
        self.refresh(id)?;
        Ok(info)
    }

    /// Checks changed Unity `.meta` files for missing, orphan, colliding GUID, or case issues.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Read`].
    pub fn unity_meta_issues(&self, id: u32) -> Result<Vec<MetaIssue>, Error> {
        let open = self.get(id)?;
        let status = self.read_status_cached(&open, &open.repo)?;
        Ok(unity::check_meta_issues(&open.repo, &status))
    }

    /// Returns whether Unity Editor lockfile is present AND `range` touches `Assets/`.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Command`].
    pub fn unity_check_open_assets(&self, id: u32, range: &str) -> Result<bool, Error> {
        let open = self.get(id)?;
        let open_editor = unity::find_unity_root(open.repo.root())
            .is_some_and(|project| unity::is_editor_open(&project));
        if !open_editor {
            return Ok(false);
        }
        unity::range_touches_assets(&*self.git()?, open.repo.root(), range)
    }

    /// Inspects `.gitignore`, `.gitattributes`, and Unity EditorSettings `Force Text` status.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Read`].
    pub fn unity_repo_setup_status(&self, id: u32) -> Result<UnityRepoSetupStatus, Error> {
        let open = self.get(id)?;
        repo_setup::unity_repo_setup_status(&open.repo)
    }

    /// Writes missing standard Unity `.gitignore` and/or `.gitattributes` entries.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Read`].
    pub fn unity_apply_repo_setup(
        &self,
        id: u32,
        write_gitignore: bool,
        write_gitattributes: bool,
    ) -> Result<UnityRepoSetupStatus, Error> {
        self.exclusive(id, "Set up the Unity repo", |open, _| {
            repo_setup::apply_unity_repo_setup(&open.repo, write_gitignore, write_gitattributes)
        })
    }

    /// Drafts a commit message from staged changes using an available local AI CLI.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Refused`], or [`Error::Command`].
    pub fn ai_draft_commit_message(
        &self,
        id: u32,
        provider: Option<&str>,
    ) -> Result<String, Error> {
        let open = self.get(id)?;
        ai::draft_commit_message(&*self.git()?, &open.repo, provider)
    }

    /// Writes `target`'s agent instructions into repo `id`; returns the files written.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Read`].
    pub fn agent_setup(
        &self,
        id: u32,
        target: AgentTarget,
        with_hooks: bool,
    ) -> Result<String, Error> {
        self.exclusive(id, "Set up coding agent", |open, _| {
            let hook = write_agent_setup(open.repo.root(), target, with_hooks)?;
            let rel = target.rel_path();
            Ok(hook.map_or_else(|| rel.to_owned(), |hook| format!("{rel} + {hook}")))
        })
    }
}
