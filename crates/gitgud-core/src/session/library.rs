use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use serde::Serialize;

use super::tasks::Slot;
use super::write::RefreshKind;
use super::{Session, lock};
use crate::cli::GitCli;
use crate::jobs::{self, JobKind, JobRun, JobSpec};
use crate::paths::folder_key;
use crate::repo::{self, Error, Repo};
use crate::sync::map_bounded;
use crate::task::{Cancel, Progress};

const FETCHES_AT_ONCE: usize = 4;

/// Progress emitted per completed repository during [`Session::fetch_paths`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct FetchManyProgress {
    pub done: usize,
    pub total: usize,
    pub path: String,
    pub error: Option<String>,
}

struct FetchRootGuard<'a> {
    active: &'a Mutex<HashSet<PathBuf>>,
    root: PathBuf,
}

impl Drop for FetchRootGuard<'_> {
    fn drop(&mut self) {
        lock(self.active).remove(&self.root);
    }
}

impl Session {
    /// Fetches all remotes in parallel across `paths`, coordinating with active repo tasks,
    /// reporting each completed repo through `on_progress`, and refreshing `library` summaries.
    ///
    /// # Errors
    /// [`Error::Cancelled`] if cancelled before finishing, or [`Error::Read`] / [`Error::Git`].
    pub fn fetch_paths(
        &self,
        library: &crate::library::LibraryStore,
        paths: &[String],
        cancel: &Cancel,
        on_progress: impl Fn(FetchManyProgress) + Send + Sync,
    ) -> Result<Vec<crate::library::RepoSummary>, Error> {
        let total = paths.len();
        if total == 0 {
            return Ok(Vec::new());
        }
        let spec = JobSpec::new(
            JobKind::Fetch,
            if total == 1 {
                "Fetch 1 repo".to_owned()
            } else {
                format!("Fetch {total} repos")
            },
        )
        .cancel(cancel.clone());
        self.as_job(spec, |job| {
            job.start();
            self.fetch_paths_in(job, library, paths, cancel, on_progress)
        })
    }

    /// Fetches open repo `id` within the job under way, as [`Session::fetch`] does: refs
    /// paused, a refs-only refresh after, then the tab is told to read again.
    fn fetch_open(&self, id: u32, git: &GitCli, cancel: &Cancel) -> Result<(), Error> {
        let open = self.get(id)?;
        let _refs_paused = open.slot.pause_refs();
        let (_slot, task_cancel) = self.start_task_with(id, Slot::Now, cancel.child())?;
        let fetched = open.repo.fetch(git, true, &mut |_| {}, &task_cancel);
        self.show_fetched(id, &open, fetched)?;
        let opened = self.refresh_inner(id, RefreshKind::RefsOnly, false)?;
        if opened.graph_version != open.graph_version {
            open.slot.report_change();
        }
        Ok(())
    }

    fn fetch_paths_in(
        &self,
        job: &JobRun,
        library: &crate::library::LibraryStore,
        paths: &[String],
        cancel: &Cancel,
        on_progress: impl Fn(FetchManyProgress) + Send + Sync,
    ) -> Result<Vec<crate::library::RepoSummary>, Error> {
        let on_progress = |update: FetchManyProgress| {
            let name = Path::new(&update.path)
                .file_name()
                .map_or_else(|| update.path.clone(), |n| n.to_string_lossy().into_owned());
            match &update.error {
                None => job.log(jobs::LogKind::Out, format!("fetched {name}")),
                Some(e) => job.log(jobs::LogKind::Error, format!("{name}: {e}")),
            }
            job.progress(&Progress {
                phase: "Fetching repos".to_owned(),
                percent: u8::try_from(update.done * 100 / update.total.max(1)).unwrap_or(100),
                done: update.done as u64,
                total: update.total as u64,
                bytes: None,
                cancellable: true,
            });
            on_progress(update);
        };
        let git = &*self.git()?;
        let parent_job = jobs::current();
        let done = AtomicUsize::new(0);
        map_bounded(paths, FETCHES_AT_ONCE, |path| {
            let _entered = parent_job.as_ref().map(|h| jobs::enter(h.clone()));
            if cancel.is_cancelled() {
                return;
            }
            let error = self.fetch_path(path, git, cancel).err();
            on_progress(FetchManyProgress {
                done: done.fetch_add(1, Ordering::Relaxed) + 1,
                total: paths.len(),
                path: path.clone(),
                error: error.map(|e| e.to_string()),
            });
        });
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        self.library_summaries(library, paths)
    }

    /// Fetches the repo at `path`, through its tab when it is open in one.
    fn fetch_path(&self, path: &str, git: &GitCli, cancel: &Cancel) -> Result<(), Error> {
        let repo = repo::open(path)?;
        let key = folder_key(repo.root());
        let _only_one = self
            .try_claim_fetch(key.clone())
            .ok_or_else(|| Error::Refused("already fetching this repository".into()))?;
        let open_id = self
            .lock()
            .iter()
            .find(|(_, o)| o.slot.root_key == key)
            .map(|(&id, _)| id);
        match open_id {
            Some(id) => self.fetch_open(id, git, cancel),
            None => repo.fetch(git, true, &mut |_| {}, cancel),
        }
    }

    /// As [`LibraryStore::refresh_summaries`](crate::library::LibraryStore::refresh_summaries),
    /// with the status a repo open in a tab already has.
    ///
    /// # Errors
    /// [`Error::Read`] if writing the updated cache fails.
    pub fn library_summaries(
        &self,
        library: &crate::library::LibraryStore,
        paths: &[String],
    ) -> Result<Vec<crate::library::RepoSummary>, Error> {
        library.refresh_summaries_with(paths, |path| self.watched_status(path))
    }

    /// The watched open repo at `path` and its status. `None` when there is none, or its folder is gone.
    fn watched_status(&self, path: &Path) -> Option<(Arc<Repo>, crate::repo::Status)> {
        let key = folder_key(path);
        let open = self
            .lock()
            .values()
            .find(|o| o.slot.root_key == key && o.slot.watched())
            .cloned()?;
        if !path.join(".git").exists() {
            return None;
        }
        let status = self.read_status_cached(&open, &open.repo).ok()?;
        Some((open.repo, status))
    }

    fn try_claim_fetch(&self, root: PathBuf) -> Option<FetchRootGuard<'_>> {
        let mut active = lock(&self.active_fetches);
        if active.insert(root.clone()) {
            Some(FetchRootGuard {
                active: &self.active_fetches,
                root,
            })
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_library_takes_an_open_tabs_status_instead_of_scanning() {
        let repos = [(); 2].map(|()| crate::testing::TestRepo::init());
        for repo in &repos {
            repo.write("a.txt", "1\n").commit_all("init");
        }
        let dir = tempfile::tempdir().unwrap();
        let library = crate::library::LibraryStore::load(dir.path().join("l.json")).unwrap();
        let session = Session::default();
        let watched = session.open_watched(repos[0].path(), |_| {}).unwrap().id;
        session.open(repos[1].path()).unwrap();
        let paths = repos
            .each_ref()
            .map(|r| r.path().to_string_lossy().into_owned());
        let dirty = || {
            let summaries = session.library_summaries(&library, &paths).unwrap();
            summaries.iter().map(|s| s.dirty_count).collect::<Vec<_>>()
        };
        assert_eq!(dirty(), [0, 0]);
        // Opening may refresh the index in the background, after which a status is read afresh.
        while !lock(&session.index_stat_refreshes).is_empty() {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }

        // Only the tab's kept status knows of this one.
        let open = session.get(watched).unwrap();
        lock(&open.slot.status)
            .as_mut()
            .unwrap()
            .status
            .entries
            .push(crate::repo::Entry {
                path: "kept.txt".into(),
                kind: crate::repo::EntryKind::Untracked,
                index: None,
                worktree: None,
                lfs: false,
            });
        repos[1].write("b.txt", "2\n");
        assert_eq!(dirty(), [1, 1]);
    }
}
