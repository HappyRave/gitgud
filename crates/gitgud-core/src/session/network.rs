use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime};

use rayon::prelude::*;
use serde::Serialize;

use super::keeper::Wake;
use super::write::RefreshKind;
use super::{OpenRepo, Opened, Session, config_stamp, lock};
use crate::cli::GitCli;
use crate::jobs::{self, JobId, JobKind, JobRun, JobSpec, JobState};
use crate::lfs;
use crate::merge::MergeOutcome;
use crate::oplog::OpLog;
use crate::partial_lfs;
use crate::rebase::RebaseOutcome;
use crate::remote::{PullOutcome, PullStrategy};
use crate::repo::{Error, Repo};
use crate::task::{Cancel, Progress};

/// Network jobs the user started that run at once, across repos; the rest queue.
pub const PARALLEL_NETWORK: usize = 3;

#[derive(Default)]
pub(super) struct Tasks {
    running: HashMap<PathBuf, Task>,
    /// Queued network jobs, oldest first.
    queue: Vec<Waiter>,
}

/// A running network task: the background fetch gives way to one the user started.
#[derive(Clone)]
struct Task {
    cancel: Cancel,
    background: bool,
    /// Counts against [`PARALLEL_NETWORK`].
    counted: bool,
    /// The job it runs, with its title.
    job: Option<(JobId, String)>,
}

struct Waiter {
    key: PathBuf,
    job: JobId,
    title: String,
    /// The job ahead of it on the same repo: when that one fails or is
    /// cancelled, this one is skipped.
    after: Option<(JobId, String)>,
}

/// How a network task gets its repo.
pub(super) enum Slot<'a> {
    /// Gives way to the user's tasks; refused when anything runs or waits.
    Background,
    /// Refused when anything but a background task runs or waits.
    Now,
    /// Waits its turn as `job`.
    Queue(&'a JobRun),
}

impl Tasks {
    /// Why waiter `at` can't run yet, or `None` when it can.
    fn holds(&self, at: usize) -> Option<String> {
        let me = &self.queue[at];
        if let Some(ahead) = self.queue[..at].iter().find(|w| w.key == me.key) {
            return Some(format!("after {}", ahead.title));
        }
        if let Some(task) = self.running.get(&me.key)
            && !task.background
        {
            return Some(match &task.job {
                Some((_, title)) => format!("after {title}"),
                None => "after another remote operation".to_owned(),
            });
        }
        let busy = self.running.values().filter(|t| t.counted).count();
        let ready_ahead = (0..at)
            .filter(|&i| {
                let w = &self.queue[i];
                !self.queue[..i].iter().any(|v| v.key == w.key)
                    && self.running.get(&w.key).is_none_or(|t| t.background)
            })
            .count();
        (busy + ready_ahead >= PARALLEL_NETWORK).then(|| "waiting for a slot".to_owned())
    }
}

/// Removes a task from [`Session::tasks`] when it ends, panicking or not.
pub(super) struct TaskSlot<'a> {
    tasks: &'a Mutex<Tasks>,
    tasks_cv: &'a Condvar,
    key: PathBuf,
}

impl Drop for TaskSlot<'_> {
    fn drop(&mut self) {
        lock(self.tasks).running.remove(&self.key);
        self.tasks_cv.notify_all();
    }
}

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

/// The refreshed repo after a push, and the files it was asked to unlock but couldn't.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PushResult {
    pub opened: Opened,
    pub still_locked: Vec<String>,
}

impl Session {
    /// Fetches every remote of repo `id`, reporting progress, then refreshes.
    /// [`Session::cancel`] stops it. Not recorded in the op log: it only moves
    /// remote-tracking refs.
    ///
    /// # Errors
    /// [`Error::Refused`] when a remote task is already running,
    /// [`Error::Cancelled`], or git's error.
    pub fn fetch(
        &self,
        id: u32,
        prune: bool,
        mut on_progress: impl FnMut(Progress),
    ) -> Result<Opened, Error> {
        let open = self.get(id)?;
        let prev_version = open.graph_version;
        let git = &self.git()?;
        let spec = JobSpec::new(JobKind::Fetch, "Fetch").steps(&["Fetch", "Update view"]);
        let res = self.run_task(id, spec, |job, cancel| {
            let _refs_paused = open.slot.pause_refs();
            let mut on_progress = |p: Progress| {
                job.progress(&p);
                on_progress(p);
            };
            job.step("Fetch");
            open.repo.fetch(git, prune, &mut on_progress, cancel)?;
            job.step("Update view");
            on_progress(Progress::uncancellable_step("Updating view"));
            self.refresh_inner(id, RefreshKind::RefsOnly, false)
        })?;
        if res.graph_version != prev_version
            && let Ok(current) = self.get(id)
        {
            self.maybe_auto_maintain(&current);
        }
        Ok(res)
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
        mut on_progress: impl FnMut(Progress),
    ) -> Result<PullResult, Error> {
        let open = self.get(id)?;
        let git = &self.git()?;
        open.repo.ensure_idle()?;
        let target = open.repo.pull_target()?;
        let spec = JobSpec::new(JobKind::Pull, format!("Pull {}", target.upstream_short)).steps(&[
            "Fetch",
            "LFS files",
            "Update files",
            "Update view",
        ]);
        // One slot from the fetch to the end: a job queued behind this one waits for all of it.
        self.run_task(id, spec, |job, cancel| {
            let refs_paused = open.slot.pause_refs();
            let mut on_progress = |p: Progress| {
                job.progress(&p);
                on_progress(p);
            };
            job.step("Fetch");
            on_progress(Progress::step(&match &target.remote {
                Some(remote) => format!("Fetching {remote}"),
                None => "Fetching".to_owned(),
            }));
            open.repo.fetch_remote(
                git,
                target.remote.as_deref(),
                false,
                &mut on_progress,
                cancel,
            )?;
            let (_ahead, behind) = open.repo.upstream_counts(&target.upstream_full)?;
            // Downloaded up front: the checkout's LFS filter would fetch each file in turn.
            if behind > 0
                && let Some(remote) = &target.remote
            {
                job.step("LFS files");
                open.repo.fetch_lfs_for_pull(
                    git,
                    remote,
                    &target.upstream_full,
                    false,
                    &mut on_progress,
                    cancel,
                )?;
            }
            if behind == 0 {
                job.step("Update view");
                on_progress(Progress::uncancellable_step("Updating view"));
                return Ok(PullResult {
                    opened: self.refresh_inner(id, RefreshKind::RefsOnly, false)?,
                    outcome: PullOutcome::UpToDate,
                    lfs: None,
                });
            }
            drop(refs_paused);
            job.step("Update files");
            self.pull_integrate(
                id,
                &open,
                &target,
                strategy,
                remember,
                job,
                cancel,
                &mut on_progress,
            )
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
        on_progress: &mut dyn FnMut(Progress),
    ) -> Result<PullResult, Error> {
        if remember && matches!(strategy, PullStrategy::Merge | PullStrategy::Rebase) {
            self.exclusive(id, "Remember pull strategy", |open, git| {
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
            .integrate(id, target, effective, on_progress)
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
                    on_progress,
                    cancel,
                )?;
                lock(&open.slot.lfs_follow).take();
                Ok((outcome, followed.plan.take().map(|_| followed)))
            });
        job.step("Update view");
        match integrated {
            Ok((outcome, lfs)) => {
                on_progress(Progress::uncancellable_step("Updating view"));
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
        on_progress: &mut dyn FnMut(Progress),
    ) -> Result<PullOutcome, Error> {
        let upstream = target.upstream_short.as_str();
        let started = Instant::now();
        let (outcome, timing_label) = self.exclusive(id, "Update files", |open, git| {
            let repo = &open.repo;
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
            on_progress(Progress::uncancellable_step("Saving undo snapshot"));
            let log = OpLog::for_repo(repo);
            if ahead == 0 || strategy == PullStrategy::FfOnly {
                let paths = repo.merge_paths(git, upstream)?;
                let action = format!("Pull {upstream}");
                log.record_destructive(repo, git, &action, &paths, || {
                    on_progress(Progress::uncancellable_step("Updating files"));
                    repo.fast_forward(git, upstream, &mut |mut p| {
                        p.cancellable = false;
                        on_progress(p);
                    })?;
                    on_progress(Progress::uncancellable_step("Saving undo snapshot"));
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
                on_progress(Progress::uncancellable_step("Updating files"));
                stopped = if rebase {
                    repo.rebase(git, upstream)? == RebaseOutcome::Stopped
                } else {
                    repo.merge(git, upstream)? == MergeOutcome::Conflicts
                };
                on_progress(Progress::uncancellable_step("Saving undo snapshot"));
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

    /// Pushes `branch` to `remote`'s `remote_branch`, reporting progress, then gives back the
    /// LFS locks on `unlock`. Force pushes strictly use `--force-with-lease`. Not recorded in
    /// the op log because pushes cannot be undone remotely.
    ///
    /// # Errors
    /// [`Error::Refused`], [`Error::Cancelled`], or git's error.
    #[allow(clippy::too_many_arguments)]
    pub fn push(
        &self,
        id: u32,
        remote: &str,
        branch: &str,
        remote_branch: &str,
        set_upstream: bool,
        force_with_lease: bool,
        unlock: &[String],
        mut on_progress: impl FnMut(Progress),
    ) -> Result<PushResult, Error> {
        let open = self.get(id)?;
        let git = &self.git()?;
        let title = match (force_with_lease, branch == remote_branch) {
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
            let _refs_paused = open.slot.pause_refs();
            let mut on_progress = |p: Progress| {
                job.progress(&p);
                on_progress(p);
            };
            job.step("Push");
            open.repo.push(
                git,
                remote,
                branch,
                remote_branch,
                set_upstream,
                force_with_lease,
                &mut on_progress,
                cancel,
            )?;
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
                opened: self.refresh_inner(id, RefreshKind::RefsOnly, set_upstream)?,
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
        let open = self.get(id)?;
        let git = &*self.git()?;
        let spec = JobSpec::new(JobKind::Push, format!("Delete {remote}/{branch}"));
        self.run_task(id, spec, |_, cancel| {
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

    /// Runs `f` as network job `spec` on repo `id`, once the job's turn comes
    /// (see [`Session::start_task`]).
    pub(super) fn run_task<T>(
        &self,
        id: u32,
        spec: JobSpec,
        f: impl FnOnce(&JobRun, &Cancel) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.as_job(self.repo_job(id, spec)?, |job| {
            let (_slot, cancel) = self.start_task(id, Slot::Queue(job))?;
            f(job, &cancel)
        })
    }

    /// `spec` for repo `id`.
    pub(super) fn repo_job(&self, id: u32, spec: JobSpec) -> Result<JobSpec, Error> {
        Ok(spec.repo(id, self.get(id)?.repo.root()))
    }

    /// Runs `f` as `spec`'s job: this thread's job while it runs (git's output
    /// goes to its log), ended with `f`'s result. Queued until `f` starts it.
    pub(super) fn as_job<T>(
        &self,
        spec: JobSpec,
        f: impl FnOnce(&JobRun) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let job = self.jobs.add(spec);
        let res = {
            let _current = jobs::enter(job.handle());
            f(&job)
        };
        job.finish(&res);
        res
    }

    /// Registers repo `id`'s network task. One the user starts cancels the
    /// background fetch and waits for it to stop. A [`Slot::Queue`] task waits
    /// behind anything else on its repo and for one of [`PARALLEL_NETWORK`] slots,
    /// and starts its job; it is skipped ([`Error::Cancelled`]) when the job ahead
    /// of it on the repo fails or is cancelled.
    pub(super) fn start_task(
        &self,
        id: u32,
        slot: Slot<'_>,
    ) -> Result<(TaskSlot<'_>, Cancel), Error> {
        let cancel = match &slot {
            Slot::Queue(job) => job.cancel_token().clone(),
            _ => Cancel::default(),
        };
        self.start_task_with(id, slot, cancel)
    }

    pub(super) fn start_task_with(
        &self,
        id: u32,
        slot: Slot<'_>,
        cancel: Cancel,
    ) -> Result<(TaskSlot<'_>, Cancel), Error> {
        let key = self.get(id)?.slot.root_key.clone();
        let job = match slot {
            Slot::Queue(job) => job,
            Slot::Background | Slot::Now => {
                let background = matches!(slot, Slot::Background);
                let give_up = Instant::now() + Duration::from_secs(5);
                loop {
                    let mut tasks = lock(&self.tasks);
                    let queued = tasks.queue.iter().any(|w| w.key == key);
                    match tasks.running.get(&key) {
                        None if !queued => {
                            tasks.running.insert(
                                key.clone(),
                                Task {
                                    cancel: cancel.clone(),
                                    background,
                                    counted: false,
                                    job: None,
                                },
                            );
                            return Ok((self.task_slot(key), cancel));
                        }
                        Some(running)
                            if running.background && !background && Instant::now() < give_up =>
                        {
                            running.cancel.cancel();
                            let _ = self.tasks_cv.wait_timeout(tasks, Duration::from_millis(25));
                        }
                        _ => {
                            return Err(Error::Refused(
                                "a remote operation is already running".into(),
                            ));
                        }
                    }
                }
            }
        };
        let mut tasks = lock(&self.tasks);
        let after = tasks
            .queue
            .iter()
            .rev()
            .find(|w| w.key == key)
            .map(|w| (w.job, w.title.clone()))
            .or_else(|| {
                tasks
                    .running
                    .get(&key)
                    .filter(|t| !t.background)
                    .and_then(|t| t.job.clone())
            });
        tasks.queue.push(Waiter {
            key: key.clone(),
            job: job.id(),
            title: job.title(),
            after,
        });
        loop {
            let at = tasks
                .queue
                .iter()
                .position(|w| w.job == job.id())
                .expect("a waiter stays queued until it leaves");
            let skip = tasks.queue[at].after.as_ref().and_then(|(ahead, title)| {
                matches!(
                    self.jobs.state_of(*ahead),
                    Some(JobState::Failed | JobState::Cancelled)
                )
                .then(|| format!("Skipped: {title} didn't finish"))
            });
            if skip.is_some() || cancel.is_cancelled() {
                tasks.queue.remove(at);
                drop(tasks);
                self.tasks_cv.notify_all();
                if let Some(reason) = skip {
                    job.note(reason);
                }
                return Err(Error::Cancelled);
            }
            // The job ahead leaves its slot a moment before it is marked ended:
            // until then, whether this one runs or is skipped isn't known.
            let ahead_live = tasks.queue[at].after.as_ref().and_then(|(ahead, title)| {
                self.jobs
                    .state_of(*ahead)
                    .is_some_and(|s| !s.ended())
                    .then(|| format!("after {title}"))
            });
            match tasks.holds(at).or(ahead_live) {
                None => {
                    if let Some(bg) = tasks.running.get(&key) {
                        // Only a background task can be here: it gives way.
                        bg.cancel.cancel();
                    } else {
                        tasks.queue.remove(at);
                        tasks.running.insert(
                            key.clone(),
                            Task {
                                cancel: cancel.clone(),
                                background: false,
                                counted: true,
                                job: Some((job.id(), job.title())),
                            },
                        );
                        drop(tasks);
                        job.start();
                        return Ok((self.task_slot(key), cancel));
                    }
                }
                Some(reason) => job.waiting(Some(reason)),
            }
            tasks = self
                .tasks_cv
                .wait_timeout(tasks, Duration::from_millis(50))
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }

    fn task_slot(&self, key: PathBuf) -> TaskSlot<'_> {
        TaskSlot {
            tasks: &self.tasks,
            tasks_cv: &self.tasks_cv,
            key,
        }
    }

    /// Whether a network task the user started runs or waits on the repo at `key`.
    pub(super) fn network_busy(&self, key: &Path) -> bool {
        let tasks = lock(&self.tasks);
        tasks.running.get(key).is_some_and(|t| !t.background)
            || tasks.queue.iter().any(|w| w.key == key)
    }

    /// Cancels repo `id`'s running remote task. Returns whether one was running.
    pub fn cancel(&self, id: u32) -> bool {
        let Ok(open) = self.get(id) else {
            return false;
        };
        match lock(&self.tasks).running.get(&open.slot.root_key) {
            Some(task) => {
                task.cancel.cancel();
                true
            }
            None => false,
        }
    }

    /// Cancels the network task running on the repo at `key`, and the ones waiting for it.
    pub(super) fn cancel_all_at(&self, key: &Path) {
        let tasks = lock(&self.tasks);
        if let Some(task) = tasks.running.get(key) {
            task.cancel.cancel();
        }
        for waiter in tasks.queue.iter().filter(|w| w.key == key) {
            self.jobs.cancel(waiter.job);
        }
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
        if open.repo.merge_state().ok().flatten().is_some()
            || open.repo.rebase_state().ok().flatten().is_some()
            || open.repo.sequencer_state().ok().flatten().is_some()
        {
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
            git.run_background_cancellable(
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
            )?;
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
        self.push_tag_with_progress(id, remote, name, |_| {})
    }

    /// Pushes tag `name` to `remote`, reporting progress and supporting cancellation.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Refused`], [`Error::Cancelled`], or [`Error::Command`].
    pub fn push_tag_with_progress(
        &self,
        id: u32,
        remote: &str,
        name: &str,
        mut on_progress: impl FnMut(Progress),
    ) -> Result<(), Error> {
        let open = self.get(id)?;
        let git = &*self.git()?;
        let spec = JobSpec::new(JobKind::Push, format!("Push tag {name}"));
        self.run_task(id, spec, |job, cancel| {
            let _refs_paused = open.slot.pause_refs();
            let mut on_progress = |p: Progress| {
                job.progress(&p);
                on_progress(p);
            };
            open.repo
                .push_tag_with_progress(git, remote, name, &mut on_progress, cancel)
        })
    }

    /// Deletes tag `name` from `remote`.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Refused`], [`Error::Cancelled`], or [`Error::Command`].
    pub fn delete_remote_tag(&self, id: u32, remote: &str, name: &str) -> Result<(), Error> {
        self.delete_remote_tag_with_progress(id, remote, name, |_| {})
    }

    /// Deletes tag `name` from `remote`, reporting progress and supporting cancellation.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Refused`], [`Error::Cancelled`], or [`Error::Command`].
    pub fn delete_remote_tag_with_progress(
        &self,
        id: u32,
        remote: &str,
        name: &str,
        mut on_progress: impl FnMut(Progress),
    ) -> Result<(), Error> {
        let open = self.get(id)?;
        let git = &*self.git()?;
        let spec = JobSpec::new(JobKind::Push, format!("Delete tag {name} on {remote}"));
        self.run_task(id, spec, |job, cancel| {
            let _refs_paused = open.slot.pause_refs();
            let mut on_progress = |p: Progress| {
                job.progress(&p);
                on_progress(p);
            };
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

    fn net(title: &str) -> JobSpec {
        JobSpec::new(JobKind::Fetch, title)
    }

    fn open_repos(session: &Session, n: usize) -> (Vec<crate::testing::TestRepo>, Vec<u32>) {
        let repos: Vec<_> = (0..n)
            .map(|_| {
                let r = crate::testing::TestRepo::init();
                r.write("a.txt", "a\n").commit_all("init");
                r
            })
            .collect();
        let ids = repos
            .iter()
            .map(|r| session.open(r.path()).unwrap().id)
            .collect();
        (repos, ids)
    }

    /// Waits until job `id` is queued with `reason`.
    fn wait_for(session: &Session, id: JobId, reason: &str) {
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            let job = session.jobs.list().into_iter().find(|j| j.id == id);
            if job.as_ref().and_then(|j| j.waiting.as_deref()) == Some(reason) {
                return;
            }
            assert!(Instant::now() < until, "never waited {reason:?}: {job:?}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn a_second_task_on_a_repo_queues_behind_the_first() {
        let session = Session::default();
        let (_repos, ids) = open_repos(&session, 1);
        let first = session.jobs.add(net("Pull origin/main"));
        let (slot, _) = session.start_task(ids[0], Slot::Queue(&first)).unwrap();
        assert_eq!(first.state(), JobState::Running);
        let second = session.jobs.add(net("Push main"));
        std::thread::scope(|s| {
            let waiting = s.spawn(|| session.start_task(ids[0], Slot::Queue(&second)).map(drop));
            wait_for(&session, second.id(), "after Pull origin/main");
            assert_eq!(second.state(), JobState::Queued);
            drop(slot);
            first.finish(&Ok::<(), Error>(()));
            waiting.join().unwrap().unwrap();
        });
        assert_eq!(second.state(), JobState::Running);
        second.finish(&Ok::<(), Error>(()));
    }

    #[test]
    fn a_queued_task_waits_for_the_one_ahead_to_end_after_its_slot_is_freed() {
        let session = Session::default();
        let (_repos, ids) = open_repos(&session, 1);
        let first = session.jobs.add(net("Fetch"));
        let (slot, _) = session.start_task(ids[0], Slot::Queue(&first)).unwrap();
        let second = session.jobs.add(net("Fetch"));
        std::thread::scope(|s| {
            let waiting = s.spawn(|| session.start_task(ids[0], Slot::Queue(&second)).map(drop));
            wait_for(&session, second.id(), "after Fetch");
            drop(slot);
            std::thread::sleep(Duration::from_millis(200));
            assert_eq!(
                second.state(),
                JobState::Queued,
                "started before Fetch ended"
            );
            first.finish(&Err::<(), _>(Error::Cancelled));
            assert!(matches!(waiting.join().unwrap(), Err(Error::Cancelled)));
        });
        second.finish(&Err::<(), _>(Error::Cancelled));
    }

    #[test]
    fn a_queued_task_is_skipped_when_the_one_ahead_fails() {
        let session = Session::default();
        let (_repos, ids) = open_repos(&session, 1);
        let first = session.jobs.add(net("Pull origin/main"));
        let (slot, _) = session.start_task(ids[0], Slot::Queue(&first)).unwrap();
        let second = session.jobs.add(net("Push main"));
        let second_id = second.id();
        std::thread::scope(|s| {
            let waiting = s.spawn(|| session.start_task(ids[0], Slot::Queue(&second)).map(drop));
            wait_for(&session, second_id, "after Pull origin/main");
            first.finish(&Err::<(), _>(Error::Refused("rejected".into())));
            assert!(matches!(waiting.join().unwrap(), Err(Error::Cancelled)));
            drop(slot);
        });
        second.finish(&Err::<(), _>(Error::Cancelled));
        let job = session.jobs.detail(second_id).unwrap().job;
        assert_eq!(job.state, JobState::Cancelled);
        assert_eq!(
            job.error.as_deref(),
            Some("Skipped: Pull origin/main didn't finish")
        );
    }

    #[test]
    fn only_three_network_jobs_run_at_once() {
        let session = Session::default();
        let (_repos, ids) = open_repos(&session, PARALLEL_NETWORK + 1);
        let runs: Vec<_> = (0..PARALLEL_NETWORK)
            .map(|i| session.jobs.add(net(&format!("Fetch {i}"))))
            .collect();
        let mut slots: Vec<_> = runs
            .iter()
            .zip(&ids)
            .map(|(run, &id)| session.start_task(id, Slot::Queue(run)).unwrap().0)
            .collect();
        let last = session.jobs.add(net("Fetch last"));
        std::thread::scope(|s| {
            let waiting = s.spawn(|| {
                session
                    .start_task(ids[PARALLEL_NETWORK], Slot::Queue(&last))
                    .map(drop)
            });
            wait_for(&session, last.id(), "waiting for a slot");
            slots.pop();
            waiting.join().unwrap().unwrap();
        });
        assert_eq!(last.state(), JobState::Running);
        drop(slots);
        for run in runs {
            run.finish(&Ok::<(), Error>(()));
        }
        last.finish(&Ok::<(), Error>(()));
    }

    #[test]
    fn background_tasks_give_way_and_are_refused_while_others_wait() {
        let session = Session::default();
        let (_repos, ids) = open_repos(&session, 1);
        let (bg_slot, bg_cancel) = session.start_task(ids[0], Slot::Background).unwrap();
        let mine = session.jobs.add(net("Fetch"));
        let mine_slot = std::thread::scope(|s| {
            let waiting = s.spawn(|| session.start_task(ids[0], Slot::Queue(&mine)).map(|r| r.0));
            let until = Instant::now() + Duration::from_secs(10);
            while !bg_cancel.is_cancelled() {
                assert!(
                    Instant::now() < until,
                    "the background task was never cancelled"
                );
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(session.start_task(ids[0], Slot::Background).is_err());
            drop(bg_slot);
            waiting.join().unwrap().unwrap()
        });
        assert!(session.start_task(ids[0], Slot::Background).is_err());
        drop(mine_slot);
        assert!(session.start_task(ids[0], Slot::Background).is_ok());
        mine.finish(&Ok::<(), Error>(()));
    }

    #[test]
    fn cancelling_a_queued_job_takes_it_out_of_the_queue() {
        let session = Session::default();
        let (_repos, ids) = open_repos(&session, 1);
        let first = session.jobs.add(net("Fetch"));
        let (_slot, _) = session.start_task(ids[0], Slot::Queue(&first)).unwrap();
        let second = session.jobs.add(net("Push main"));
        std::thread::scope(|s| {
            let waiting = s.spawn(|| session.start_task(ids[0], Slot::Queue(&second)).map(drop));
            wait_for(&session, second.id(), "after Fetch");
            assert!(session.jobs.cancel(second.id()));
            assert!(matches!(waiting.join().unwrap(), Err(Error::Cancelled)));
        });
        assert!(lock(&session.tasks).queue.is_empty());
        first.finish(&Ok::<(), Error>(()));
        second.finish(&Err::<(), _>(Error::Cancelled));
    }

    #[test]
    fn a_fetch_is_a_job_with_its_steps_and_git_output() {
        let session = Session::default();
        let upstream = crate::testing::TestRepo::init();
        upstream.write("a.txt", "a\n").commit_all("init");
        let (repos, ids) = open_repos(&session, 1);
        repos[0].git(&[
            "remote",
            "add",
            "origin",
            &upstream.path().display().to_string(),
        ]);
        session.fetch(ids[0], false, |_| {}).unwrap();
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
