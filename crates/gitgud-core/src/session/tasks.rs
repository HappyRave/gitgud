use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

use super::{Session, lock};
use crate::jobs::{self, JobId, JobRun, JobSpec, JobState};
use crate::repo::Error;
use crate::task::Cancel;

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

impl Session {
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
        match slot {
            Slot::Queue(job) => self.wait_turn(key, job, cancel),
            Slot::Background => self.take_now(key, true, cancel),
            Slot::Now => self.take_now(key, false, cancel),
        }
    }

    fn take_now(
        &self,
        key: PathBuf,
        background: bool,
        cancel: Cancel,
    ) -> Result<(TaskSlot<'_>, Cancel), Error> {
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
                Some(running) if running.background && !background && Instant::now() < give_up => {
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

    fn wait_turn(
        &self,
        key: PathBuf,
        job: &JobRun,
        cancel: Cancel,
    ) -> Result<(TaskSlot<'_>, Cancel), Error> {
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
        let mut last_waiting: Option<String> = None;
        loop {
            let at = tasks
                .queue
                .iter()
                .position(|w| w.job == job.id())
                .expect("a waiter stays queued until it leaves");
            // Read once: the job ahead can end between two reads.
            let ahead = tasks.queue[at]
                .after
                .as_ref()
                .and_then(|(id, title)| Some((self.jobs.state_of(*id)?, title)));
            let skip = ahead
                .filter(|(state, _)| matches!(state, JobState::Failed | JobState::Cancelled))
                .map(|(_, title)| format!("Skipped: {title} didn't finish"));
            // The job ahead leaves its slot a moment before it is marked ended:
            // until then, whether this one runs or is skipped isn't known.
            let ahead_live = ahead
                .filter(|(state, _)| !state.ended())
                .map(|(_, title)| format!("after {title}"));
            if skip.is_some() || cancel.is_cancelled() {
                tasks.queue.remove(at);
                drop(tasks);
                self.tasks_cv.notify_all();
                if let Some(reason) = skip {
                    job.note(reason);
                }
                return Err(Error::Cancelled);
            }
            let waiting_reason = match tasks.holds(at).or(ahead_live) {
                None => {
                    if let Some(bg) = tasks.running.get(&key) {
                        // Only a background task can be here: it gives way.
                        bg.cancel.cancel();
                        None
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
                Some(reason) => Some(reason),
            };
            if let Some(reason) = waiting_reason
                && last_waiting.as_deref() != Some(reason.as_str())
            {
                drop(tasks);
                job.waiting(Some(reason.clone()));
                last_waiting = Some(reason);
                tasks = lock(&self.tasks);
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::JobKind;
    use crate::testing::TestRepo;

    fn net(title: &str) -> JobSpec {
        JobSpec::new(JobKind::Fetch, title)
    }

    fn open_repos(session: &Session, n: usize) -> (Vec<TestRepo>, Vec<u32>) {
        let repos: Vec<_> = (0..n)
            .map(|_| {
                let r = TestRepo::init();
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
    fn whoever_hears_that_a_task_waits_can_ask_about_the_tasks() {
        use std::sync::Arc;

        let session = Arc::new(Session::default());
        let (_repos, ids) = open_repos(&session, 1);
        let first = session.jobs.add(net("Fetch"));
        let (slot, _) = session.start_task(ids[0], Slot::Queue(&first)).unwrap();
        let second = session.jobs.add(net("Push main"));
        let (heard, listening) = std::sync::mpsc::channel();
        let asked = Arc::downgrade(&session);
        session.jobs.set_listener(move |job, _| {
            if job.waiting.is_some()
                && let Some(session) = asked.upgrade()
            {
                let _ = heard.send(session.tasks.try_lock().is_ok());
            }
        });
        std::thread::scope(|s| {
            let waiting = s.spawn(|| session.start_task(ids[0], Slot::Queue(&second)).map(drop));
            wait_for(&session, second.id(), "after Fetch");
            assert_eq!(
                listening.recv_timeout(Duration::from_secs(5)),
                Ok(true),
                "told while the tasks were locked"
            );
            drop(slot);
            first.finish(&Ok::<(), Error>(()));
            waiting.join().unwrap().unwrap();
        });
        second.finish(&Ok::<(), Error>(()));
    }

    #[test]
    fn a_pull_that_waited_its_turn_pulls_the_branch_checked_out_by_then() {
        use crate::remote::{PullOutcome, PullStrategy};
        use crate::testing::rev;

        let repo = TestRepo::init();
        repo.write("a.txt", "a\n").commit_all("init");
        let origin = tempfile::tempdir().unwrap();
        let bare = origin.path().join("origin.git");
        repo.git(&["clone", "-q", "--bare", ".", bare.to_str().unwrap()]);
        repo.git(&["remote", "add", "origin", bare.to_str().unwrap()]);
        for branch in ["side", "main"] {
            repo.git(&["checkout", "-q", "-B", branch, "main"]);
            repo.write(&format!("{branch}.txt"), "new\n")
                .commit_all(branch);
            repo.git(&["push", "-q", "-u", "origin", branch]);
            repo.git(&["reset", "-q", "--hard", "HEAD~1"]);
        }
        let main = rev(&repo, "main");
        let session = Session::default();
        let id = session.open(repo.path()).unwrap().id;

        let first = session.jobs.add(net("Fetch"));
        let (slot, _) = session.start_task(id, Slot::Queue(&first)).unwrap();
        let pulled = std::thread::scope(|s| {
            let pull = s.spawn(|| session.pull(id, PullStrategy::Auto, false));
            let until = Instant::now() + Duration::from_secs(10);
            while !session.jobs.list().iter().any(|j| j.waiting.is_some()) {
                assert!(Instant::now() < until, "{:?}", session.jobs.list());
                std::thread::sleep(Duration::from_millis(10));
            }
            session.checkout(id, "side").unwrap();
            drop(slot);
            first.finish(&Ok::<(), Error>(()));
            pull.join().unwrap().unwrap()
        });
        assert_eq!(pulled.outcome, PullOutcome::FastForwarded);
        assert_eq!(rev(&repo, "side"), rev(&repo, "origin/side"));
        assert_eq!(rev(&repo, "main"), main);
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
    fn a_queued_task_never_runs_after_a_cancelled_one_whenever_it_ends() {
        let session = Session::default();
        let (_repos, ids) = open_repos(&session, 1);
        for round in 0..100 {
            let first = session.jobs.add(net("Pull origin/main"));
            let (slot, _) = session.start_task(ids[0], Slot::Queue(&first)).unwrap();
            let second = session.jobs.add(net("Push main"));
            let ran = std::thread::scope(|s| {
                let waiting =
                    s.spawn(|| session.start_task(ids[0], Slot::Queue(&second)).map(drop));
                while lock(&session.tasks).queue.is_empty() {
                    std::thread::yield_now();
                }
                drop(slot);
                let end = Instant::now() + Duration::from_nanos(round * 100);
                while Instant::now() < end {
                    std::hint::spin_loop();
                }
                first.finish(&Err::<(), _>(Error::Cancelled));
                waiting.join().unwrap().is_ok()
            });
            assert!(!ran, "round {round}");
            second.finish(&Err::<(), _>(Error::Cancelled));
        }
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
}
