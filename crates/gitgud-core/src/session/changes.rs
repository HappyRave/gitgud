use std::time::Instant;

use super::{Opened, Session};
use crate::ignore::{GITIGNORE, IgnoreScope};
use crate::oplog::{OpLog, label_paths};
use crate::repo::Error;
use crate::unity;
use crate::unity_yaml::{self, UnityYamlDiff};
use crate::worktree::LineSelect;

/// `paths` and the `.meta` partner of each (or the asset of a `.meta`): all
/// [`unity::expand_meta_pairs`] needs the status of.
fn with_meta_partners(paths: &[String]) -> Vec<String> {
    let mut out = Vec::with_capacity(paths.len() * 2);
    for p in paths {
        out.push(p.clone());
        if let Some(twin) = unity::meta_twin(p) {
            out.push(twin);
        }
    }
    out
}

fn label_paths_meta(
    verb: &str,
    original: &[String],
    expanded: &[String],
    paired: &[String],
) -> String {
    if paired.is_empty() {
        return label_paths(verb, original);
    }
    if original.len() == 1 && paired.len() == 1 {
        format!("{verb} {} + {}", original[0], paired[0])
    } else {
        format!("{verb} {} files (+ .meta)", expanded.len())
    }
}

impl Session {
    /// Saves working-copy changes into a new stash; undoable with Ctrl+Z.
    ///
    /// # Errors
    /// See [`Repo::stash_save`].
    pub fn stash_save(
        &self,
        id: u32,
        message: Option<&str>,
        include_untracked: bool,
    ) -> Result<Opened, Error> {
        let action = match message.map(str::trim).filter(|m| !m.is_empty()) {
            Some(m) => format!("Stash \"{m}\""),
            None => "Stash changes".into(),
        };
        self.write_destructive_with(
            id,
            &action,
            |repo, _| repo.stash_save_paths(include_untracked),
            |repo, git| repo.stash_save(git, message, include_untracked),
        )
    }

    /// Saves only `paths`' changes (with their changed `.meta`s) into a new stash; undoable with Ctrl+Z.
    ///
    /// # Errors
    /// See [`Repo::stash_files`].
    pub fn stash_files(
        &self,
        id: u32,
        message: Option<&str>,
        paths: &[String],
    ) -> Result<Opened, Error> {
        let started = Instant::now();
        let action = self.exclusive_paths(id, "Stash", |open, git| {
            let status = open.repo.status_of(&with_meta_partners(paths))?;
            let (paths, _) = unity::expand_meta_pairs_for(&status, paths, unity::MetaPairMode::Any);
            let action = label_paths("Stash", &paths);
            OpLog::for_repo(&open.repo).record_destructive(
                &open.repo,
                git,
                &action,
                &paths,
                || open.repo.stash_files(git, message, &paths),
            )?;
            Ok((action, paths))
        })?;
        self.record_timing(&action, started);
        self.refresh(id)
    }

    /// Adds the pattern covering `path` at `scope` to `.gitignore`; undoable with Ctrl+Z.
    ///
    /// # Errors
    /// See [`Repo::ignore`].
    pub fn ignore(&self, id: u32, path: &str, scope: IgnoreScope) -> Result<Opened, Error> {
        self.write_destructive_with(
            id,
            &format!("Ignore {path}"),
            |_, _| Ok(vec![GITIGNORE.to_owned()]),
            |repo, _| repo.ignore(path, scope),
        )
    }

    /// Applies `stash@{index}` to the working copy; undoable with Ctrl+Z.
    ///
    /// # Errors
    /// See [`Repo::stash_apply`].
    pub fn stash_apply(&self, id: u32, index: usize) -> Result<Opened, Error> {
        let action = format!("Apply stash@{{{index}}}");
        self.write_destructive_with(
            id,
            &action,
            |repo, _| repo.stash_paths(index),
            |repo, git| repo.stash_apply(git, index),
        )
    }

    /// Applies `stash@{index}` and removes it on success; undoable with Ctrl+Z.
    ///
    /// # Errors
    /// See [`Repo::stash_pop`].
    pub fn stash_pop(&self, id: u32, index: usize) -> Result<Opened, Error> {
        let action = format!("Pop stash@{{{index}}}");
        self.write_destructive_with(
            id,
            &action,
            |repo, _| repo.stash_paths(index),
            |repo, git| repo.stash_pop(git, index),
        )
    }

    /// Drops `stash@{index}`; undoable with Ctrl+Z.
    ///
    /// # Errors
    /// See [`Repo::stash_drop`].
    pub fn stash_drop(&self, id: u32, index: usize) -> Result<Opened, Error> {
        let action = format!("Drop stash@{{{index}}}");
        self.write(id, &action, |repo, git| repo.stash_drop(git, index))
    }

    /// Stages `hunk` of `path` in repo `id`, undoable via Ctrl+Z.
    ///
    /// # Errors
    /// As [`Session::write`] / [`Repo::stage_hunk`].
    pub fn stage_hunk(
        &self,
        id: u32,
        path: &str,
        hunk: crate::worktree::HunkHeader,
    ) -> Result<Opened, Error> {
        let action = format!("Stage hunk in {path}");
        self.write_paths(id, &action, &[path.to_owned()], |repo, git| {
            repo.stage_hunk(git, path, hunk)
        })
    }

    /// Unstages `hunk` of `path` in repo `id`, undoable via Ctrl+Z.
    ///
    /// # Errors
    /// As [`Session::write`] / [`Repo::unstage_hunk`].
    pub fn unstage_hunk(
        &self,
        id: u32,
        path: &str,
        hunk: crate::worktree::HunkHeader,
    ) -> Result<Opened, Error> {
        let action = format!("Unstage hunk in {path}");
        self.write_paths(id, &action, &[path.to_owned()], |repo, git| {
            repo.unstage_hunk(git, path, hunk)
        })
    }

    /// Discards `hunk` of `path` in repo `id`, snapshotting first for Ctrl+Z.
    ///
    /// # Errors
    /// As [`Session::write_destructive`] / [`Repo::discard_hunk`].
    pub fn discard_hunk(
        &self,
        id: u32,
        path: &str,
        hunk: crate::worktree::HunkHeader,
    ) -> Result<Opened, Error> {
        let action = format!("Discard hunk in {path}");
        let paths = [path.to_owned()];
        self.write_destructive(id, &action, &paths, |repo, git| {
            repo.discard_hunk(git, path, hunk)
        })
    }

    /// Stages selected line indices within one hunk of `path`, undoable via Ctrl+Z.
    ///
    /// # Errors
    /// As [`Repo::stage_lines`].
    pub fn stage_lines(&self, id: u32, path: &str, select: &LineSelect) -> Result<Opened, Error> {
        let action = format!("Stage {} lines in {path}", select.lines.len());
        self.write_paths(id, &action, &[path.to_owned()], |repo, git| {
            repo.stage_lines(git, path, select)
        })
    }

    /// Unstages selected line indices within one hunk of `path`, undoable via Ctrl+Z.
    ///
    /// # Errors
    /// As [`Repo::unstage_lines`].
    pub fn unstage_lines(&self, id: u32, path: &str, select: &LineSelect) -> Result<Opened, Error> {
        let action = format!("Unstage {} lines in {path}", select.lines.len());
        self.write_paths(id, &action, &[path.to_owned()], |repo, git| {
            repo.unstage_lines(git, path, select)
        })
    }

    /// Discards selected line indices within one hunk of `path`, snapshotting first for Ctrl+Z.
    ///
    /// # Errors
    /// As [`Repo::discard_lines`].
    pub fn discard_lines(&self, id: u32, path: &str, select: &LineSelect) -> Result<Opened, Error> {
        let action = format!("Discard {} lines in {path}", select.lines.len());
        let paths = [path.to_owned()];
        self.write_destructive(id, &action, &paths, |repo, git| {
            repo.discard_lines(git, path, select)
        })
    }

    /// Stages `paths`, auto-pairing matching `.meta` <-> asset changes present in status.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Read`], or git's error.
    pub fn stage(&self, id: u32, paths: &[String]) -> Result<Opened, Error> {
        if paths.is_empty() {
            return self.refresh(id);
        }
        let started = Instant::now();
        let action = self.exclusive_paths(id, "Stage", |open, git| {
            let (expanded, action) = if unity::find_unity_root(open.repo.root()).is_some() {
                let status = open.repo.status_of(&with_meta_partners(paths))?;
                let (expanded, paired) =
                    unity::expand_meta_pairs_for(&status, paths, unity::MetaPairMode::Stage);
                let action = label_paths_meta("Stage", paths, &expanded, &paired);
                (expanded, action)
            } else {
                (paths.to_vec(), label_paths("Stage", paths))
            };
            OpLog::for_repo(&open.repo)
                .record(&open.repo, git, &action, || open.repo.stage(git, &expanded))?;
            Ok((action, expanded))
        })?;
        self.record_timing(&action, started);
        self.refresh(id)
    }

    /// Unstages `paths`, auto-pairing matching `.meta` <-> asset changes present in status.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Read`], or git's error.
    pub fn unstage(&self, id: u32, paths: &[String]) -> Result<Opened, Error> {
        if paths.is_empty() {
            return self.refresh(id);
        }
        let started = Instant::now();
        let action = self.exclusive_paths(id, "Unstage", |open, git| {
            let (expanded, action) = if unity::find_unity_root(open.repo.root()).is_some() {
                let status = open.repo.status_of(&with_meta_partners(paths))?;
                let (expanded, paired) =
                    unity::expand_meta_pairs_for(&status, paths, unity::MetaPairMode::Unstage);
                let action = label_paths_meta("Unstage", paths, &expanded, &paired);
                (expanded, action)
            } else {
                (paths.to_vec(), label_paths("Unstage", paths))
            };
            OpLog::for_repo(&open.repo).record(&open.repo, git, &action, || {
                open.repo.unstage(git, &expanded)
            })?;
            Ok((action, expanded))
        })?;
        self.record_timing(&action, started);
        self.refresh(id)
    }

    /// Discards `paths`, auto-pairing matching `.meta` <-> asset changes present in status; undoable.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Read`], or git's error.
    pub fn discard(&self, id: u32, paths: &[String]) -> Result<Opened, Error> {
        if paths.is_empty() {
            return self.refresh(id);
        }
        let started = Instant::now();
        let action = self.exclusive_paths(id, "Discard", |open, git| {
            let (expanded, action) = if unity::find_unity_root(open.repo.root()).is_some() {
                let status = open.repo.status_of(&with_meta_partners(paths))?;
                let (expanded, paired) =
                    unity::expand_meta_pairs_for(&status, paths, unity::MetaPairMode::Discard);
                let action = label_paths_meta("Discard", paths, &expanded, &paired);
                (expanded, action)
            } else {
                (paths.to_vec(), label_paths("Discard", paths))
            };
            OpLog::for_repo(&open.repo).record_destructive(
                &open.repo,
                git,
                &action,
                &expanded,
                || open.repo.discard(git, &expanded),
            )?;
            Ok((action, expanded))
        })?;
        self.record_timing(&action, started);
        self.refresh(id)
    }

    /// Structural property diff of a working-copy Unity YAML file (staged or unstaged).
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Refused`], or [`Error::Read`].
    pub fn worktree_unity_diff(
        &self,
        id: u32,
        path: &str,
        side: crate::worktree::Side,
    ) -> Result<UnityYamlDiff, Error> {
        let open = self.get(id)?;
        unity_yaml::worktree_unity_diff(&open.repo, path, side)
    }

    /// Structural property diff of a Unity YAML file in a historical commit.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Refused`], or [`Error::Read`].
    pub fn commit_unity_diff(
        &self,
        id: u32,
        commit: &str,
        path: &str,
    ) -> Result<UnityYamlDiff, Error> {
        let open = self.get(id)?;
        unity_yaml::commit_unity_diff(&open.repo, commit, path)
    }
}
