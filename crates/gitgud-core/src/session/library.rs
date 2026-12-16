use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use serde::Serialize;

use super::network::Slot;
use super::{Session, lock};
use crate::jobs::{self, JobKind, JobRun, JobSpec};
use crate::paths::folder_key;
use crate::repo::{self, Error, Repo};
use crate::task::{Cancel, Progress};

/// Progress emitted per completed repository during [`Session::fetch_paths`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FetchManyUpdate {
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
        on_progress: impl Fn(FetchManyUpdate) + Send + Sync,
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

    fn fetch_paths_in(
        &self,
        job: &JobRun,
        library: &crate::library::LibraryStore,
        paths: &[String],
        cancel: &Cancel,
        on_progress: impl Fn(FetchManyUpdate) + Send + Sync,
    ) -> Result<Vec<crate::library::RepoSummary>, Error> {
        let total = paths.len();
        let on_progress = |update: FetchManyUpdate| {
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
        let done = std::sync::atomic::AtomicUsize::new(0);
        let next = std::sync::atomic::AtomicUsize::new(0);
        let workers = total.clamp(1, 4);
        std::thread::scope(|s| {
            for _ in 0..workers {
                s.spawn(|| {
                    loop {
                        if cancel.is_cancelled() {
                            break;
                        }
                        let idx = next.fetch_add(1, Ordering::Relaxed);
                        if idx >= total {
                            break;
                        }
                        let path = &paths[idx];
                        let err = match repo::open(path) {
                            Ok(r) => {
                                let canonical = folder_key(r.root());
                                let _root_guard = match self.try_claim_fetch(canonical.clone()) {
                                    Some(g) => g,
                                    None => {
                                        let n = done.fetch_add(1, Ordering::Relaxed) + 1;
                                        on_progress(FetchManyUpdate {
                                            done: n,
                                            total,
                                            path: path.clone(),
                                            error: Some("already fetching this repository".into()),
                                        });
                                        continue;
                                    }
                                };
                                let open_id = self
                                    .lock()
                                    .iter()
                                    .find(|(_, o)| o.slot.root_key == canonical)
                                    .map(|(&id, _)| id);
                                let res = if let Some(id) = open_id {
                                    match self.start_task_with(id, Slot::Now, cancel.child()) {
                                        Ok((_slot, task_cancel)) => git
                                            .run_with_progress(
                                                r.root(),
                                                &["fetch", "--all", "--prune"],
                                                &mut |_| {},
                                                &task_cancel,
                                            )
                                            .map(drop),
                                        Err(e) => Err(e),
                                    }
                                } else {
                                    git.run_with_progress(
                                        r.root(),
                                        &["fetch", "--all", "--prune"],
                                        &mut |_| {},
                                        cancel,
                                    )
                                    .map(drop)
                                };
                                res.err().map(|e| e.to_string())
                            }
                            Err(e) => Some(e.to_string()),
                        };
                        let n = done.fetch_add(1, Ordering::Relaxed) + 1;
                        on_progress(FetchManyUpdate {
                            done: n,
                            total,
                            path: path.clone(),
                            error: err,
                        });
                    }
                });
            }
        });
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        self.library_summaries(library, paths)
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
