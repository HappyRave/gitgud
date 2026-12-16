use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::{OpenRepo, Session, lock};
use crate::jobs::{self, JobKind, JobSpec, Jobs};
use crate::paths::folder_key;
use crate::repo::{self, Error};
use crate::unity_yaml;

const AUTO_MAINTAIN_EVERY: Duration = Duration::from_secs(30 * 60);

const AUTO_MAINTAIN_MIN_COMMITS: usize = 500;

struct CommitGraphGuard {
    writes: Arc<Mutex<HashMap<PathBuf, bool>>>,
    key: PathBuf,
    armed: bool,
}

impl Drop for CommitGraphGuard {
    fn drop(&mut self) {
        if self.armed {
            lock(&self.writes).remove(&self.key);
        }
    }
}

/// Builds a Unity repo's GUID index in the background, so the first 3D preview
/// or structural diff doesn't wait for it.
pub(super) fn warm_guid_index(jobs: &Jobs, repo: &Arc<repo::Repo>) {
    if crate::unity::find_unity_root(repo.root()).is_none() {
        return;
    }
    background_job(jobs, repo, "Index Unity GUIDs", |repo| {
        unity_yaml::repo_guid_index(repo);
    });
}

pub(super) fn prune_disk_cache(jobs: &Jobs, repo: &Arc<repo::Repo>) {
    background_job(jobs, repo, "Prune the preview cache", |repo| {
        crate::disk_cache::DiskCache::new(repo).prune(crate::disk_cache::BUDGET);
    });
}

/// Runs `work` on its own thread as background job `title` on `repo`.
fn background_job(
    jobs: &Jobs,
    repo: &Arc<repo::Repo>,
    title: &str,
    work: impl FnOnce(&repo::Repo) + Send + 'static,
) {
    let job = jobs.add(
        JobSpec::new(JobKind::Maintenance, title)
            .root(repo.root())
            .background()
            .uncancellable(),
    );
    let repo = repo.clone();
    std::thread::spawn(move || {
        job.start();
        {
            let _current = jobs::enter(job.handle());
            work(&repo);
        }
        job.finish(&Ok::<(), Error>(()));
    });
}

impl Session {
    pub(super) fn maybe_auto_maintain(&self, open: &OpenRepo) {
        if open.graph.len() < AUTO_MAINTAIN_MIN_COMMITS {
            return;
        }
        {
            let mut last = lock(&self.last_auto_maintain);
            if let Some(prev) = last.get(&open.slot.root_key)
                && prev.elapsed() < AUTO_MAINTAIN_EVERY
            {
                return;
            }
            last.insert(open.slot.root_key.clone(), Instant::now());
        }
        let Ok(git) = self.git() else {
            return;
        };
        let repo = open.repo.clone();
        let jobs = self.jobs.clone();
        std::thread::spawn(move || {
            let job = jobs.start(
                JobSpec::new(JobKind::Maintenance, "git maintenance")
                    .root(repo.root())
                    .background()
                    .uncancellable(),
            );
            let res = {
                let _current = jobs::enter(job.handle());
                git.run_background(repo.root(), &["maintenance", "run", "--auto"])
            };
            if let Err(e) = &res {
                eprintln!(
                    "gitgud: background git maintenance failed for {}: {e}",
                    repo.root().display()
                );
            }
            job.finish(&res);
        });
    }

    /// Brings `repo`'s commit-graph up to date in the background (graph walks are ~10×
    /// faster with one). One write per repo folder at a time.
    pub(super) fn keep_commit_graph(&self, open: &OpenRepo) {
        if open.graph.is_empty() {
            return;
        }
        let repo = &open.repo;
        let git = match self.git() {
            Ok(git) => git,
            Err(e) => {
                eprintln!("gitgud: no git to write the commit-graph with: {e}");
                return;
            }
        };
        let key = folder_key(repo.gix().common_dir());
        {
            let mut writes = lock(&self.commit_graph_writes);
            if let Some(again) = writes.get_mut(&key) {
                *again = true;
                return;
            }
            writes.insert(key.clone(), false);
        }
        let repo = repo.clone();
        let writes = self.commit_graph_writes.clone();
        let jobs = self.jobs.clone();
        std::thread::spawn(move || {
            let mut guard = CommitGraphGuard {
                writes: writes.clone(),
                key: key.clone(),
                armed: true,
            };
            loop {
                let job = jobs.start(
                    JobSpec::new(JobKind::Maintenance, "Update commit-graph")
                        .root(repo.root())
                        .background()
                        .uncancellable(),
                );
                let res = {
                    let _current = jobs::enter(job.handle());
                    repo.update_commit_graph(&git)
                };
                if let Err(e) = &res {
                    eprintln!(
                        "gitgud: cannot write the commit-graph of {}: {e}",
                        repo.root().display()
                    );
                }
                job.finish(&res);
                let mut pending = lock(&writes);
                if pending.get(&key) == Some(&true) {
                    pending.insert(key.clone(), false);
                    continue;
                }
                pending.remove(&key);
                guard.armed = false;
                break;
            }
        });
    }

    /// Returns whether `.git/objects/info/commit-graph` (or chain) exists.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`].
    pub fn has_commit_graph(&self, id: u32) -> Result<bool, Error> {
        let open = self.get(id)?;
        Ok(open.repo.has_commit_graph())
    }

    /// Writes `git commit-graph write --reachable --changed-paths` for faster graph loads.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Command`].
    pub fn write_commit_graph(&self, id: u32) -> Result<(), Error> {
        self.exclusive(id, "Write commit-graph", |open, git| {
            open.repo.write_commit_graph(git)
        })
    }
}
