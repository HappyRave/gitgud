use std::time::{Duration, Instant, SystemTime};

use rayon::prelude::*;
use serde::Serialize;

use super::keeper::Wake;
use super::tasks::Slot;
use super::write::RefreshKind;
use super::{OpenRepo, Opened, Session, config_stamp, lock};
use crate::cli::GitCli;
use crate::jobs::{self, JobKind, JobRun, JobSpec};
use crate::lfs;
use crate::merge::MergeOutcome;
use crate::oplog::OpLog;
use crate::partial_lfs;
use crate::rebase::RebaseOutcome;
use crate::remote::{PullOutcome, PullStrategy, PushSpec};
use crate::repo::{Error, Repo};
use crate::task::{Cancel, Progress};

/// The outcome of a pull operation alongside the refreshed repo state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PullResult {
    pub opened: Opened,
    pub outcome: PullOutcome,
    /// What a partial repo downloaded for its scenes, or left waiting (no plan).
    pub lfs: Option<partial_lfs::Followed>,
}

/// Unlocks `paths` side by side and returns the ones that stay locked.
fn unlock_all(git: &GitCli, repo: &Repo, paths: &[String], job: &JobRun) -> Vec<String> {
    crate::sync::io_pool().install(|| {
        paths
            .par_iter()
            .filter(|path| {
                let _current = jobs::enter(job.handle());
                lfs::lfs_unlock(git, repo, path, false).is_err()
            })
            .cloned()
            .collect()
    })
}

/// Fetches `target`'s remote and the LFS files of what it brings; how many commits behind the
/// branch now is.
fn fetch_upstream(
    git: &GitCli,
    repo: &Repo,
    target: &crate::remote::PullTarget,
    job: &JobRun,
    cancel: &Cancel,
) -> Result<u32, Error> {
    let mut on_progress = |p: Progress| job.progress(&p);
    job.step("Fetch");
    on_progress(Progress::step(&match &target.remote {
        Some(remote) => format!("Fetching {remote}"),
        None => "Fetching".to_owned(),
    }));
    repo.fetch_remote(
        git,
        target.remote.as_deref(),
        false,
        &mut on_progress,
        cancel,
    )?;
    let (_ahead, behind) = repo.upstream_counts(&target.upstream_full)?;
    // Downloaded up front: the checkout's LFS filter would fetch each file in turn.
    if behind > 0
        && let Some(remote) = &target.remote
    {
        job.step("LFS files");
        repo.fetch_lfs_for_pull(
            git,
            remote,
            &target.upstream_full,
            false,
            &mut on_progress,
            cancel,
        )?;
    }
    Ok(behind)
}

/// The refreshed repo after a push, and the files it was asked to unlock but couldn't.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PushResult {
    pub opened: Opened,
    pub still_locked: Vec<String>,
}

impl Session {
    /// Fetches every remote of repo `id`, then refreshes.
    /// [`Session::cancel`] stops it. Not recorded in the op log: it only moves
    /// remote-tracking refs.
    ///
    /// # Errors
    /// [`Error::Refused`] when a remote task is already running,
    /// [`Error::Cancelled`], or git's error.
    pub fn fetch(&self, id: u32, prune: bool) -> Result<Opened, Error> {
        let git = &self.git()?;
        let spec = JobSpec::new(JobKind::Fetch, "Fetch").steps(&["Fetch", "Update view"]);
        let (res, prev_version) = self.run_task(id, spec, |job, cancel| {
            let open = self.get(id)?;
            let prev_version = open.graph_version;
            let _refs_paused = open.slot.pause_refs();
            let mut on_progress = |p: Progress| job.progress(&p);
            job.step("Fetch");
            let fetched = open.repo.fetch(git, prune, &mut on_progress, cancel);
            self.show_fetched(id, &open, fetched)?;
            job.step("Update view");
            on_progress(Progress::uncancellable_step("Updating view"));
            let refreshed = self.refresh_inner(id, RefreshKind::RefsOnly, false)?;
            Ok((refreshed, prev_version))
        })?;
        if res.graph_version != prev_version
            && let Ok(current) = self.get(id)
        {
            self.maybe_auto_maintain(&current);
        }
        Ok(res)
    }

    /// `fetched` back; when it failed, the refs it moved before that are shown first.
    pub(super) fn show_fetched<T>(
        &self,
        id: u32,
        open: &OpenRepo,
        fetched: Result<T, Error>,
    ) -> Result<T, Error> {
        if fetched.is_err() {
            match self.refresh_inner(id, RefreshKind::RefsOnly, false) {
                Ok(now) if now.graph_version != open.graph_version => open.slot.report_change(),
                Ok(_) => {}
                Err(e) => eprintln!("gitgud: cannot refresh after a failed fetch: {e}"),
            }
        }
        fetched
    }

    /// Fetches the current branch's upstream remote and integrates changes using
    /// `strategy`. Honouring `pull.rebase` / `pull.ff` (defaulting to fast-forward
    /// only) when `strategy` is [`PullStrategy::Auto`]. Undoable locally.
    ///
    /// # Errors
    /// [`Error::Refused`], [`Error::Cancelled`], or git's error.
    pub fn pull(
        &self,
        id: u32,
        strategy: PullStrategy,
        remember: bool,
    ) -> Result<PullResult, Error> {
        let title = {
            let open = self.get(id)?;
            open.repo.ensure_idle()?;
            format!("Pull {}", open.repo.pull_target()?.upstream_short)
        };
        let git = &self.git()?;
        let spec = JobSpec::new(JobKind::Pull, title).steps(&[
            "Fetch",
            "LFS files",
            "Update files",
            "Update view",
        ]);
        // One slot from the fetch to the end: a job queued behind this one waits for all of it.
        self.run_task(id, spec, |job, cancel| {
            let open = self.get(id)?;
            open.repo.ensure_idle()?;
            let target = open.repo.pull_target()?;
            let refs_paused = open.slot.pause_refs();
            let fetched = fetch_upstream(git, &open.repo, &target, job, cancel);
            let behind = self.show_fetched(id, &open, fetched)?;
            if behind == 0 {
                job.step("Update view");
                job.progress(&Progress::uncancellable_step("Updating view"));
                return Ok(PullResult {
                    opened: self.refresh_inner(id, RefreshKind::RefsOnly, false)?,
                    outcome: PullOutcome::UpToDate,
                    lfs: None,
                });
            }
            drop(refs_paused);
            job.step("Update files");
            self.pull_integrate(id, &open, &target, strategy, remember, job, cancel)
        })
    }

    /// The rest of [`Session::pull`] once the upstream is fetched: brings it in,
    /// follows partial LFS, refreshes.
    #[allow(clippy::too_many_arguments)]
    fn pull_integrate(
        &self,
        id: u32,
        open: &OpenRepo,
        target: &crate::remote::PullTarget,
        strategy: PullStrategy,
        remember: bool,
        job: &JobRun,
        cancel: &Cancel,
    ) -> Result<PullResult, Error> {
        if remember && matches!(strategy, PullStrategy::Merge | PullStrategy::Rebase) {
            self.exclusive_no_files(id, "Remember pull strategy", |open, git| {
                open.repo
                    .set_pull_rebase(git, strategy == PullStrategy::Rebase)
            })?;
        }
        let reload_config = remember || config_stamp(&open.repo) != open.config_stamp;
        let effective = match strategy {
            PullStrategy::Auto => open.repo.configured_pull_strategy_with(reload_config)?,
            other => other,
        };
        // The fetch moved remote refs whatever happens next: the view follows either way.
        let integrated = self
            .integrate(id, target, effective, job)
            .and_then(|outcome| {
                if !matches!(
                    outcome,
                    PullOutcome::FastForwarded | PullOutcome::Merged | PullOutcome::Rebased
                ) {
                    return Ok((outcome, None));
                }
                let mut followed = partial_lfs::update(
                    &*self.git()?,
                    &self.get(id)?.repo,
                    None,
                    Some(partial_lfs::ask_above()),
                    &|step| self.exclusive(id, "Follow LFS scenes", |_, _| step()),
                    &mut |p| job.progress(&p),
                    cancel,
                )?;
                lock(&open.slot.lfs_follow).take();
                Ok((outcome, followed.plan.take().map(|_| followed)))
            });
        job.step("Update view");
        match integrated {
            Ok((outcome, lfs)) => {
                job.progress(&Progress::uncancellable_step("Updating view"));
                let opened = match outcome {
                    PullOutcome::UpToDate | PullOutcome::Diverged { .. } => {
                        let _refs_paused = open.slot.pause_refs();
                        self.refresh_inner(id, RefreshKind::RefsOnly, false)?
                    }
                    PullOutcome::FastForwarded
                    | PullOutcome::Merged
                    | PullOutcome::Rebased
                    | PullOutcome::Conflicts => self.refresh(id)?,
                };
                Ok(PullResult {
                    opened,
                    outcome,
                    lfs,
                })
            }
            Err(e) => {
                let _ = self.refresh(id);
                open.slot.report_change();
                Err(e)
            }
        }
    }

    /// Brings the fetched upstream of `target` into the current branch with
    /// `strategy` (fast-forward when it can), as one undoable write.
    fn integrate(
        &self,
        id: u32,
        target: &crate::remote::PullTarget,
        strategy: PullStrategy,
        job: &JobRun,
    ) -> Result<PullOutcome, Error> {
        let step = |phase: &str| job.progress(&Progress::uncancellable_step(phase));
        let upstream = target.upstream_short.as_str();
        let started = Instant::now();
        let (outcome, timing_label) = self.exclusive(id, "Update files", |open, git| {
            let repo = &open.repo;
            if repo.pull_target()? != *target {
                return Err(Error::Refused(format!(
                    "{} isn't the current branch any more: pull again",
                    target.branch
                )));
            }
            let (ahead, behind) = repo.upstream_counts(&target.upstream_full)?;
            if behind == 0 {
                return Ok((PullOutcome::UpToDate, None));
            }
            if strategy == PullStrategy::FfOnly && ahead > 0 {
                return Ok((
                    PullOutcome::Diverged {
                        ahead,
                        behind,
                        upstream: upstream.to_owned(),
                    },
                    None,
                ));
            }
            // The first snapshot of a big work tree hashes every file: minutes, silently.
            step("Saving undo snapshot");
            let log = OpLog::for_repo(repo);
            if ahead == 0 || strategy == PullStrategy::FfOnly {
                let paths = repo.merge_paths(git, upstream)?;
                let action = format!("Pull {upstream}");
                log.record_destructive(repo, git, &action, &paths, || {
                    step("Updating files");
                    repo.fast_forward(git, upstream, &mut |mut p| {
                        p.cancellable = false;
                        job.progress(&p);
                    })?;
                    step("Saving undo snapshot");
                    Ok(())
                })?;
                return Ok((PullOutcome::FastForwarded, Some(action)));
            }
            let rebase = match strategy {
                PullStrategy::Rebase => true,
                PullStrategy::Merge => false,
                other => {
                    return Err(Error::Read(format!(
                        "pull strategy {other:?} wasn't resolved"
                    )));
                }
            };
            let (paths, verb) = if rebase {
                (repo.rebase_paths(git, upstream)?, "rebase")
            } else {
                (repo.merge_paths(git, upstream)?, "merge")
            };
            let action = format!("Pull ({verb}) {upstream}");
            let mut stopped = false;
            log.record_destructive(repo, git, &action, &paths, || {
                step("Updating files");
                stopped = if rebase {
                    repo.rebase(git, upstream)? == RebaseOutcome::Stopped
                } else {
                    repo.merge(git, upstream)? == MergeOutcome::Conflicts
                };
                step("Saving undo snapshot");
                Ok(())
            })?;
            Ok((
                match (stopped, rebase) {
                    (true, _) => PullOutcome::Conflicts,
                    (false, true) => PullOutcome::Rebased,
                    (false, false) => PullOutcome::Merged,
                },
                Some(action),
            ))
        })?;
        if let Some(action) = timing_label {
            self.record_timing(&action, started);
        }
        Ok(outcome)
    }

    /// Runs `push`, then gives back the LFS locks on `unlock`. Not recorded in
    /// the op log because pushes cannot be undone remotely.
    ///
    /// # Errors
    /// [`Error::Refused`], [`Error::Cancelled`], or git's error.
    pub fn push(
        &self,
        id: u32,
        push: PushSpec<'_>,
        unlock: &[String],
    ) -> Result<PushResult, Error> {
        let git = &self.git()?;
        let PushSpec {
            remote,
            branch,
            remote_branch,
            ..
        } = push;
        let title = match (push.lease.is_some(), branch == remote_branch) {
            (false, true) => format!("Push {branch}"),
            (false, false) => format!("Push {branch} to {remote}/{remote_branch}"),
            (true, _) => format!("Force-push {branch}"),
        };
        let steps: &[&str] = if unlock.is_empty() {
            &["Push", "Update view"]
        } else {
            &["Push", "Unlock files", "Update view"]
        };
        let spec = JobSpec::new(JobKind::Push, title).steps(steps);
        self.run_task(id, spec, |job, cancel| {
            let open = self.get(id)?;
            let _refs_paused = open.slot.pause_refs();
            let mut on_progress = |p: Progress| job.progress(&p);
            job.step("Push");
            open.repo.push(git, push, &mut on_progress, cancel)?;
            let mut still_locked = Vec::new();
            if !unlock.is_empty() {
                job.step("Unlock files");
                on_progress(Progress::uncancellable_step(&match unlock.len() {
                    1 => "Unlocking LFS file".to_owned(),
                    n => format!("Unlocking {n} LFS files"),
                }));
                still_locked = unlock_all(git, &open.repo, unlock, job);
                open.slot.wake(Wake::Locks);
            }
            job.step("Update view");
            on_progress(Progress::uncancellable_step("Updating view"));
            Ok(PushResult {
                opened: self.refresh_inner(id, RefreshKind::RefsOnly, push.set_upstream)?,
                still_locked,
            })
        })
    }

    /// Deletes `branch` on `remote`. Irreversible remotely.
    ///
    /// # Errors
    /// See [`Repo::delete_remote_branch`].
    pub fn delete_remote_branch(
        &self,
        id: u32,
        remote: &str,
        branch: &str,
    ) -> Result<Opened, Error> {
        let git = &*self.git()?;
        let spec = JobSpec::new(JobKind::Push, format!("Delete {remote}/{branch}"));
        self.run_task(id, spec, |_, cancel| {
            let open = self.get(id)?;
            let _refs_paused = open.slot.pause_refs();
            open.repo.delete_remote_branch_with_progress(
                git,
                remote,
                branch,
                &mut |_| {},
                cancel,
            )?;
            self.refresh_inner(id, RefreshKind::RefsOnly, false)
        })
    }

    /// Quiet non-interactive background fetch when repo is idle and stale beyond `min_age_secs`.
    /// Returns `Ok(true)` if fetched and refreshed, `Ok(false)` when skipped or offline.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] if closed.
    pub fn background_refresh(&self, id: u32, min_age_secs: u64) -> Result<bool, Error> {
        let open = self.get(id)?;
        let git = &self.git()?;
        if open.repo.primary_remote_url().is_none() {
            return Ok(false);
        }
        if open.repo.ensure_idle().is_err() {
            return Ok(false);
        }
        let min_age = Duration::from_secs(min_age_secs);
        if lock(&open.slot.auto_fetched).is_some_and(|at| at.elapsed() < min_age) {
            return Ok(false);
        }
        // Gives way to a fetch, pull or push the user starts (they cancel it).
        let _refs_paused = open.slot.pause_refs();
        let Ok((_slot, cancel)) = self.start_task(id, Slot::Background) else {
            return Ok(false);
        };
        // Stamped once the task is running, so another poll doesn't pile up behind it.
        *lock(&open.slot.auto_fetched) = Some(Instant::now());
        let started = SystemTime::now();
        let spec = JobSpec::new(JobKind::Fetch, "Auto fetch")
            .background()
            .cancel(cancel.clone());
        let mut fetched = false;
        let res = self.as_job(self.repo_job(id, spec)?, |job| {
            job.start();
            let ran = git.run_background_cancellable(
                open.repo.root(),
                &[
                    "-c",
                    "maintenance.auto=false",
                    "-c",
                    "gc.auto=0",
                    "fetch",
                    "--all",
                    "--prune",
                ],
                &cancel,
            );
            self.show_fetched(id, &open, ran)?;
            fetched = true;
            // As after a fetch you start: the repo and its caches stay.
            self.refresh_inner(id, RefreshKind::RefsOnly, false)
        });
        match res {
            Ok(_) => Ok(true),
            Err(Error::Cancelled) => {
                open.repo.remove_partial_packs(started);
                Ok(false)
            }
            Err(e) if fetched => Err(e),
            Err(_) => Ok(false),
        }
    }

    /// Pushes tag `name` to `remote`.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Refused`], [`Error::Cancelled`], or [`Error::Command`].
    pub fn push_tag(&self, id: u32, remote: &str, name: &str) -> Result<(), Error> {
        let git = &*self.git()?;
        let spec = JobSpec::new(JobKind::Push, format!("Push tag {name}"));
        self.run_task(id, spec, |job, cancel| {
            let open = self.get(id)?;
            let _refs_paused = open.slot.pause_refs();
            let mut on_progress = |p: Progress| job.progress(&p);
            open.repo
                .push_tag_with_progress(git, remote, name, &mut on_progress, cancel)
        })
    }

    /// Deletes tag `name` from `remote`.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Refused`], [`Error::Cancelled`], or [`Error::Command`].
    pub fn delete_remote_tag(&self, id: u32, remote: &str, name: &str) -> Result<(), Error> {
        let git = &*self.git()?;
        let spec = JobSpec::new(JobKind::Push, format!("Delete tag {name} on {remote}"));
        self.run_task(id, spec, |job, cancel| {
            let open = self.get(id)?;
            let _refs_paused = open.slot.pause_refs();
            let mut on_progress = |p: Progress| job.progress(&p);
            open.repo
                .delete_remote_tag_with_progress(git, remote, name, &mut on_progress, cancel)
        })
    }

    /// Reaches repo `id`'s remote with the chosen git, without prompting.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Refused`] without a remote, or [`Error::Command`].
    pub fn check_remote(&self, id: u32) -> Result<crate::git_tools::RemoteCheck, Error> {
        let open = self.get(id)?;
        crate::git_tools::check_remote(&*self.git()?, open.repo.root())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::JobState;
    use crate::testing::TestRepo;

    #[test]
    fn a_fetch_is_a_job_with_its_steps_and_git_output() {
        let session = Session::default();
        let upstream = TestRepo::init();
        upstream.write("a.txt", "a\n").commit_all("init");
        let repo = TestRepo::init();
        repo.write("a.txt", "a\n").commit_all("init");
        repo.git(&[
            "remote",
            "add",
            "origin",
            &upstream.path().display().to_string(),
        ]);
        let id = session.open(repo.path()).unwrap().id;
        session.fetch(id, false).unwrap();
        let job = session
            .jobs
            .list()
            .into_iter()
            .find(|j| j.kind == JobKind::Fetch)
            .expect("a fetch job");
        assert_eq!(job.state, JobState::Done);
        let steps: Vec<_> = job
            .steps
            .iter()
            .map(|s| (s.name.as_str(), s.state))
            .collect();
        assert_eq!(
            steps,
            [
                ("Fetch", jobs::StepState::Done),
                ("Update view", jobs::StepState::Done)
            ]
        );
        let log = session.jobs.detail(job.id).unwrap().log;
        assert!(
            log.iter()
                .any(|l| l.text.starts_with("git ") && l.text.contains("fetch")),
            "{log:?}"
        );
    }
}
