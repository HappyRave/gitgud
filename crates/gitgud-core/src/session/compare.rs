use super::write::RefreshKind;
use super::{OpenRepo, Opened, Session};
use crate::change_stats::FileStat;
use crate::compare::{self, Comparison, Mode as CompareMode, Point};
use crate::diff::FileDiff;
use crate::overlap::{self, Overlap};
use crate::repo::{EntryKind, Error};
use crate::unity_yaml::UnityYamlDiff;

impl Session {
    /// Compares two points of repo `id` (R12-B compare view).
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Refused`] for a side that isn't a commit, or git errors.
    pub fn compare(
        &self,
        id: u32,
        a: &Point,
        b: &Point,
        mode: CompareMode,
    ) -> Result<Comparison, Error> {
        let open = self.get(id)?;
        let untracked = self.untracked_for(&open, a, b)?;
        compare::compare(&*self.git()?, &open.repo, a, b, mode, &untracked)
    }

    /// Line counts of the files changed between two points of repo `id`.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or as [`compare::stats`].
    pub fn compare_stats(&self, id: u32, from: &Point, to: &Point) -> Result<Vec<FileStat>, Error> {
        let open = self.get(id)?;
        let untracked = self.untracked_for(&open, from, to)?;
        compare::stats(&*self.git()?, &open.repo, from, to, &untracked)
    }

    /// The untracked files from the cached status, when `a` or `b` is the working copy.
    fn untracked_for(&self, open: &OpenRepo, a: &Point, b: &Point) -> Result<Vec<String>, Error> {
        if *a != Point::Worktree && *b != Point::Worktree {
            return Ok(Vec::new());
        }
        Ok(self
            .read_status_cached(open, &open.repo)?
            .entries
            .into_iter()
            .filter(|e| e.kind == EntryKind::Untracked)
            .map(|e| e.path)
            .collect())
    }

    /// The text diff of `path` between two points of repo `id`.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or [`Error::Read`] when neither side has `path`.
    pub fn compare_file_diff(
        &self,
        id: u32,
        from: &Point,
        to: &Point,
        path: &str,
        ignore_whitespace: bool,
    ) -> Result<FileDiff, Error> {
        compare::file_diff(&self.get(id)?.repo, from, to, path, ignore_whitespace)
    }

    /// The structural Unity YAML diff of `path` between two points of repo `id`.
    ///
    /// # Errors
    /// [`Error::Refused`] for a file that isn't text Unity YAML.
    pub fn compare_unity_diff(
        &self,
        id: u32,
        from: &Point,
        to: &Point,
        path: &str,
    ) -> Result<UnityYamlDiff, Error> {
        crate::unity_yaml::compare_unity_diff(&self.get(id)?.repo, from, to, path)
    }

    /// Takes `path` as it is at `rev` into the working copy, staged; undoable.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or git's error.
    pub fn take_version(&self, id: u32, rev: &str, path: &str) -> Result<Opened, Error> {
        let short: String = rev.chars().take(40).collect();
        let action = format!("Take {path} from {short}");
        self.write_destructive(id, &action, &[path.to_owned()], |repo, git| {
            compare::take_version(git, repo, rev, path)
        })
    }

    /// Files changed both in repo `id`'s work and on its upstream (R11-B overlap radar),
    /// from the remote-tracking refs as last fetched. `None` with nothing to compare with.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or git / read failures.
    pub fn overlap(&self, id: u32) -> Result<Option<Overlap>, Error> {
        let open = self.get(id)?;
        overlap::overlap_with(&*self.git()?, &open.repo, || {
            self.read_status_cached(&open, &open.repo)
        })
    }

    /// Whether the overlap radar also checks the main branch in repo `id` (default on).
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or a value that isn't a bool.
    pub fn overlap_main_check(&self, id: u32) -> Result<bool, Error> {
        overlap::main_check(&self.get(id)?.repo)
    }

    /// Turns the overlap radar's main-branch check on or off for repo `id`, in its local config.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or git failures.
    pub fn set_overlap_main_check(&self, id: u32, on: bool) -> Result<(), Error> {
        self.exclusive(id, "Overlap radar setting", |open, git| {
            overlap::set_main_check(git, &open.repo, on)
        })?;
        self.refresh_inner(id, RefreshKind::RefsOnly, true)
            .map(drop)
    }
}
