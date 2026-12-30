pub mod history;

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock, Weak, mpsc};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::progress::{Cancel, LfsProgress, Progress};
use crate::repo::Error;
use crate::sync::lock;

/// Log lines kept per job; older ones are dropped and counted.
pub const LOG_LINES: usize = 2_000;
/// File progress rows kept per job.
const MAX_JOB_FILES: usize = 500;
/// Progress alone notifies the listener at most this often per job.
const PROGRESS_EVERY: Duration = Duration::from_millis(40);
/// Changes this close together are saved once.
const SAVE_AFTER: Duration = Duration::from_millis(300);

pub type JobId = u64;

/// What a job does, for its icon and wording.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum JobKind {
    Fetch,
    Pull,
    Push,
    Lfs,
    Clone,
    Write,
    Maintenance,
    Update,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum JobState {
    Queued,
    Running,
    Done,
    Failed,
    Cancelled,
}

impl JobState {
    #[must_use]
    pub fn ended(self) -> bool {
        matches!(self, Self::Done | Self::Failed | Self::Cancelled)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum StepState {
    Pending,
    Running,
    Done,
    Failed,
    Skipped,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename = "JobStep", rename_all = "camelCase")]
pub struct Step {
    pub name: String,
    pub state: StepState,
    /// How long it ran, once it ended.
    pub ms: Option<u64>,
    #[serde(skip)]
    started: Option<Instant>,
}

/// A job as the strip and the drawer's list show it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    pub id: JobId,
    /// The open repo it runs on, if any.
    pub repo: Option<u32>,
    /// The folder it works in (a clone's destination, a repo's root).
    pub root: Option<String>,
    pub kind: JobKind,
    pub title: String,
    pub background: bool,
    pub cancellable: bool,
    pub state: JobState,
    /// Why a queued job waits: "after Pull origin/main", "waiting for a slot".
    pub waiting: Option<String>,
    pub steps: Vec<Step>,
    #[serde(skip_deserializing)]
    pub progress: Option<Progress>,
    /// The failure, or why it was skipped.
    pub error: Option<String>,
    /// Unix milliseconds.
    pub queued_at: u64,
    pub started_at: Option<u64>,
    pub ended_at: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum LogKind {
    /// A command line gitgud ran.
    Command,
    /// A line the command printed.
    Out,
    /// A failure.
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LogLine {
    /// Unix milliseconds.
    pub at: u64,
    pub kind: LogKind,
    pub text: String,
}

/// A file an LFS transfer moves: bytes so far of `total`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct JobFile {
    pub path: String,
    pub done: u64,
    pub total: u64,
}

/// A job with its files and log, for the drawer's detail.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct JobDetail {
    pub job: Job,
    pub files: Vec<JobFile>,
    pub log: Vec<LogLine>,
    /// Log lines dropped past [`LOG_LINES`].
    pub log_dropped: u64,
}

/// What a new job is.
#[derive(Debug, Clone)]
pub struct JobSpec {
    pub kind: JobKind,
    pub title: String,
    pub repo: Option<u32>,
    pub root: Option<String>,
    pub background: bool,
    /// Planned steps; empty for a job without a step rail.
    pub steps: Vec<&'static str>,
    pub cancellable: bool,
    /// The token [`Jobs::cancel`] sets; a new one when `None`.
    pub cancel: Option<Cancel>,
}

impl JobSpec {
    #[must_use]
    pub fn new(kind: JobKind, title: impl Into<String>) -> Self {
        Self {
            kind,
            title: title.into(),
            repo: None,
            root: None,
            background: false,
            steps: Vec::new(),
            cancellable: true,
            cancel: None,
        }
    }

    /// Cancels through `token`, one the running code already watches.
    #[must_use]
    pub fn cancel(mut self, token: Cancel) -> Self {
        self.cancel = Some(token);
        self
    }

    #[must_use]
    pub fn repo(mut self, id: u32, root: &std::path::Path) -> Self {
        self.repo = Some(id);
        self.root = Some(root.display().to_string());
        self
    }

    #[must_use]
    pub fn root(mut self, root: &std::path::Path) -> Self {
        self.root = Some(root.display().to_string());
        self
    }

    #[must_use]
    pub fn background(mut self) -> Self {
        self.background = true;
        self
    }

    #[must_use]
    pub fn steps(mut self, steps: &[&'static str]) -> Self {
        self.steps = steps.to_vec();
        self
    }

    #[must_use]
    pub fn uncancellable(mut self) -> Self {
        self.cancellable = false;
        self
    }
}

/// What the window's taskbar button shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Taskbar {
    Idle,
    /// Running, nothing counted yet.
    Busy,
    /// The mean of the counted jobs' percents.
    Percent(u8),
}

/// The taskbar for `jobs`: your live transfers (fetches, pulls, pushes, LFS, clones, updates).
/// Background jobs and writes are left out, so short or routine work never flashes it.
#[must_use]
pub fn taskbar<'a>(jobs: impl IntoIterator<Item = &'a Job>) -> Taskbar {
    let mut live = false;
    let (mut sum, mut counted) = (0u32, 0u32);
    for job in jobs {
        if job.background
            || matches!(job.kind, JobKind::Write | JobKind::Maintenance)
            || job.state.ended()
        {
            continue;
        }
        live = true;
        if let Some(p) = &job.progress
            && job.state == JobState::Running
            && (p.total > 0 || p.bytes.as_ref().is_some_and(|b| b.total > 0))
        {
            sum += u32::from(p.percent);
            counted += 1;
        }
    }
    match (live, counted) {
        (false, _) => Taskbar::Idle,
        (true, 0) => Taskbar::Busy,
        (true, n) => Taskbar::Percent(u8::try_from(sum / n).unwrap_or(100)),
    }
}

type Listener = Arc<dyn Fn(&Job, &[JobId]) + Send + Sync>;

/// Every job gitgud runs, live and recently ended. Cheap to clone.
#[derive(Clone, Default)]
pub struct Jobs(Arc<Shared>);

#[derive(Default)]
struct Shared {
    state: Mutex<Registry>,
    listener: RwLock<Option<Listener>>,
    /// Wakes the history writer, once [`Jobs::keep_history`] started it.
    history: Mutex<Option<mpsc::Sender<()>>>,
    history_path: Mutex<Option<PathBuf>>,
    history_dirty: AtomicBool,
    #[cfg(any(test, feature = "test-util"))]
    progress_seen: Mutex<Vec<Progress>>,
}

impl Shared {
    fn save_if_dirty(&self) {
        if !self.history_dirty.swap(false, Ordering::AcqRel) {
            return;
        }
        let Some(path) = lock(&self.history_path).clone() else {
            return;
        };
        let jobs = {
            let reg = lock(&self.state);
            reg.ended.iter().map(|c| lock(&c.record).detail()).collect()
        };
        if let Err(e) = history::save(&path, jobs) {
            self.history_dirty.store(true, Ordering::Release);
            eprintln!(
                "gitgud: cannot save the job history {}: {e}",
                path.display()
            );
        }
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        self.save_if_dirty();
    }
}

#[derive(Default)]
struct Registry {
    next: JobId,
    live: Vec<Arc<Cell>>,
    ended: VecDeque<Arc<Cell>>,
}

struct Cell {
    id: JobId,
    cancel: Cancel,
    /// Serializes snapshot + listener dispatch so events for one job stay ordered.
    notify_lock: Mutex<()>,
    record: Mutex<Record>,
}

struct Record {
    job: Job,
    files: Vec<JobFile>,
    file_index: HashMap<String, usize>,
    log: VecDeque<LogLine>,
    log_dropped: u64,
    notified: Option<Instant>,
}

impl Record {
    fn detail(&self) -> JobDetail {
        JobDetail {
            job: self.job.clone(),
            files: self.files.clone(),
            log: self.log.iter().cloned().collect(),
            log_dropped: self.log_dropped,
        }
    }
}

impl Jobs {
    /// Calls `listener` with the job each time one is added or changes, and with the ended
    /// jobs [`job_history::keep`] dropped when it ended.
    pub fn set_listener(&self, listener: impl Fn(&Job, &[JobId]) + Send + Sync + 'static) {
        *self.0.listener.write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(listener));
    }

    /// Every progress its jobs reported, which the listener hears throttled.
    #[cfg(any(test, feature = "test-util"))]
    #[must_use]
    pub fn progress_seen(&self) -> Vec<Progress> {
        lock(&self.0.progress_seen).clone()
    }

    /// Adds a queued job. It runs once [`JobRun::start`] is called, and ends
    /// failed if dropped before [`JobRun::finish`].
    #[must_use]
    pub fn add(&self, spec: JobSpec) -> JobRun {
        let cell = {
            let mut reg = lock(&self.0.state);
            reg.next += 1;
            let cell = Arc::new(Cell {
                id: reg.next,
                cancel: spec.cancel.unwrap_or_default(),
                notify_lock: Mutex::new(()),
                record: Mutex::new(Record {
                    job: Job {
                        id: reg.next,
                        repo: spec.repo,
                        root: spec.root,
                        kind: spec.kind,
                        title: spec.title,
                        background: spec.background,
                        cancellable: spec.cancellable,
                        state: JobState::Queued,
                        waiting: None,
                        steps: spec
                            .steps
                            .iter()
                            .map(|name| Step {
                                name: (*name).to_owned(),
                                state: StepState::Pending,
                                ms: None,
                                started: None,
                            })
                            .collect(),
                        progress: None,
                        error: None,
                        queued_at: unix_ms(),
                        started_at: None,
                        ended_at: None,
                    },
                    files: Vec::new(),
                    file_index: HashMap::new(),
                    log: VecDeque::new(),
                    log_dropped: 0,
                    notified: None,
                }),
            });
            reg.live.push(cell.clone());
            cell
        };
        let handle = JobHandle {
            jobs: self.clone(),
            cell,
        };
        handle.notify();
        JobRun {
            handle,
            finished: false,
        }
    }

    /// As [`Jobs::add`], already running.
    #[must_use]
    pub fn start(&self, spec: JobSpec) -> JobRun {
        let run = self.add(spec);
        run.start();
        run
    }

    /// Runs `f` as a job started at once: this thread's job while it runs (git's
    /// output goes to its log), ended with `f`'s result.
    ///
    /// # Errors
    /// `f`'s error.
    pub fn run<T>(
        &self,
        spec: JobSpec,
        f: impl FnOnce(&JobRun) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let job = self.start(spec);
        let res = {
            let _current = enter(job.handle());
            f(&job)
        };
        job.finish(&res);
        res
    }

    /// Live jobs in the order they were added, then ended ones, newest first.
    #[must_use]
    pub fn list(&self) -> Vec<Job> {
        let reg = lock(&self.0.state);
        reg.live
            .iter()
            .chain(reg.ended.iter())
            .map(|c| lock(&c.record).job.clone())
            .collect()
    }

    #[must_use]
    pub fn detail(&self, id: JobId) -> Option<JobDetail> {
        self.find(id).map(|c| lock(&c.record).detail())
    }

    /// [`taskbar`] over the live jobs, without copying them.
    #[must_use]
    pub fn taskbar(&self) -> Taskbar {
        let reg = lock(&self.0.state);
        let records: Vec<_> = reg.live.iter().map(|c| lock(&c.record)).collect();
        taskbar(records.iter().map(|r| &r.job))
    }

    #[must_use]
    pub fn state_of(&self, id: JobId) -> Option<JobState> {
        self.find(id).map(|c| lock(&c.record).job.state)
    }

    /// Cancels job `id` if it is live and cancellable; returns whether it was.
    pub fn cancel(&self, id: JobId) -> bool {
        let Some(cell) = self.find(id) else {
            return false;
        };
        let r = lock(&cell.record);
        if r.job.state.ended() || !r.job.cancellable {
            return false;
        }
        cell.cancel.cancel();
        true
    }

    /// Forgets ended jobs `ids`; live ones stay.
    pub fn dismiss(&self, ids: &[JobId]) {
        lock(&self.0.state).ended.retain(|c| !ids.contains(&c.id));
        self.changed();
    }

    /// Forgets every ended job.
    pub fn clear_ended(&self) {
        lock(&self.0.state).ended.clear();
        self.changed();
    }

    /// Loads the ended jobs saved at `path` (older than any of this session's) and saves the
    /// ended jobs there from now on, a moment after each change, on a thread of its own.
    pub fn keep_history(&self, path: PathBuf) {
        let mut saved = history::load(&path, unix_ms());
        {
            let mut reg = lock(&self.0.state);
            for detail in saved.iter_mut().rev() {
                reg.next += 1;
                detail.job.id = reg.next;
            }
            reg.ended
                .extend(saved.into_iter().map(|d| Arc::new(Cell::ended(d))));
        }
        let (tx, rx) = mpsc::channel();
        let shared = Arc::downgrade(&self.0);
        *lock(&self.0.history_path) = Some(path.clone());
        match std::thread::Builder::new()
            .name("gitgud-job-history".into())
            .spawn(move || write_history(&shared, &rx))
        {
            Ok(_) => *lock(&self.0.history) = Some(tx),
            Err(e) => eprintln!("gitgud: cannot start the job history writer: {e}"),
        }
    }

    /// Writes any pending job history changes synchronously.
    pub fn flush(&self) {
        self.0.save_if_dirty();
    }

    fn changed(&self) {
        self.0.history_dirty.store(true, Ordering::Release);
        if let Some(tx) = lock(&self.0.history).as_ref()
            && tx.send(()).is_err()
        {
            eprintln!("gitgud: the job history writer stopped");
        }
    }

    fn find(&self, id: JobId) -> Option<Arc<Cell>> {
        let reg = lock(&self.0.state);
        reg.live
            .iter()
            .chain(reg.ended.iter())
            .find(|c| c.id == id)
            .cloned()
    }

    /// Moves job `id` to the ended ones; returns the ended jobs that dropped out.
    fn retire(&self, id: JobId) -> Vec<JobId> {
        let mut dropped = Vec::new();
        {
            let mut reg = lock(&self.0.state);
            let Some(at) = reg.live.iter().position(|c| c.id == id) else {
                return dropped;
            };
            let cell = reg.live.remove(at);
            reg.ended.push_front(cell);
            let kept = {
                let records: Vec<_> = reg.ended.iter().map(|c| lock(&c.record)).collect();
                history::keep(
                    &records.iter().map(|r| &r.job).collect::<Vec<_>>(),
                    unix_ms(),
                )
            };
            let mut kept = kept.into_iter();
            reg.ended.retain(|c| {
                let keep = kept.next().unwrap_or(true);
                if !keep {
                    dropped.push(c.id);
                }
                keep
            });
        }
        self.changed();
        dropped
    }
}

impl Cell {
    /// A job read back from the history.
    fn ended(detail: JobDetail) -> Self {
        let file_index = detail
            .files
            .iter()
            .enumerate()
            .map(|(i, f)| (f.path.clone(), i))
            .collect();
        Self {
            id: detail.job.id,
            cancel: Cancel::default(),
            notify_lock: Mutex::new(()),
            record: Mutex::new(Record {
                job: detail.job,
                files: detail.files,
                file_index,
                log: detail.log.into(),
                log_dropped: detail.log_dropped,
                notified: None,
            }),
        }
    }
}

fn write_history(shared: &Weak<Shared>, changes: &mpsc::Receiver<()>) {
    while changes.recv().is_ok() {
        while changes.recv_timeout(SAVE_AFTER).is_ok() {}
        let Some(shared) = shared.upgrade() else {
            return;
        };
        shared.save_if_dirty();
    }
}

/// A live job: what running code reports progress, steps, files and log through.
#[derive(Clone)]
pub struct JobHandle {
    jobs: Jobs,
    cell: Arc<Cell>,
}

impl JobHandle {
    #[must_use]
    pub fn id(&self) -> JobId {
        self.cell.id
    }

    /// The job's cancel token: set by [`Jobs::cancel`].
    #[must_use]
    pub fn cancel_token(&self) -> &Cancel {
        &self.cell.cancel
    }

    #[must_use]
    pub fn title(&self) -> String {
        lock(&self.cell.record).job.title.clone()
    }

    #[must_use]
    pub fn state(&self) -> JobState {
        lock(&self.cell.record).job.state
    }

    pub(crate) fn kind_and_root(&self) -> (JobKind, Option<String>) {
        let r = lock(&self.cell.record);
        (r.job.kind, r.job.root.clone())
    }

    /// Why the job is about to end cancelled: shown as its error.
    pub fn note(&self, reason: String) {
        let mut r = lock(&self.cell.record);
        if r.job.state.ended() {
            return;
        }
        r.job.error = Some(reason);
    }

    /// Why a queued job waits, or `None` once it runs.
    pub fn waiting(&self, reason: Option<String>) {
        let changed = {
            let mut r = lock(&self.cell.record);
            if r.job.state.ended() {
                return;
            }
            let changed = r.job.waiting != reason;
            r.job.waiting = reason;
            changed
        };
        if changed {
            self.notify();
        }
    }

    pub fn progress(&self, progress: &Progress) {
        #[cfg(any(test, feature = "test-util"))]
        lock(&self.jobs.0.progress_seen).push(progress.clone());
        let due = {
            let mut r = lock(&self.cell.record);
            if r.job.state.ended() {
                return;
            }
            r.job.progress = Some(progress.clone());
            r.notified.is_none_or(|at| at.elapsed() >= PROGRESS_EVERY)
        };
        if due {
            self.notify();
        }
    }

    /// Ends the running step and runs `name`: a planned step, or one added at the end.
    pub fn step(&self, name: &str) {
        {
            let mut r = lock(&self.cell.record);
            if r.job.state.ended() {
                return;
            }
            end_running_step(&mut r.job.steps, StepState::Done);
            let at = match r.job.steps.iter().position(|s| s.name == name) {
                Some(at) => at,
                None => {
                    r.job.steps.push(Step {
                        name: name.to_owned(),
                        state: StepState::Pending,
                        ms: None,
                        started: None,
                    });
                    r.job.steps.len() - 1
                }
            };
            for s in &mut r.job.steps[..at] {
                if s.state == StepState::Pending {
                    s.state = StepState::Skipped;
                }
            }
            let step = &mut r.job.steps[at];
            step.state = StepState::Running;
            step.started = Some(Instant::now());
            step.ms = None;
        }
        self.notify();
    }

    pub fn log(&self, kind: LogKind, text: impl Into<String>) {
        let mut r = lock(&self.cell.record);
        if r.job.state.ended() {
            return;
        }
        if r.log.len() >= LOG_LINES {
            r.log.pop_front();
            r.log_dropped += 1;
        }
        r.log.push_back(LogLine {
            at: unix_ms(),
            kind,
            text: text.into(),
        });
    }

    /// An LFS file's bytes so far.
    pub fn file(&self, path: &str, done: u64, total: u64) {
        let mut r = lock(&self.cell.record);
        if r.job.state.ended() {
            return;
        }
        match r.file_index.get(path).copied() {
            Some(at) => {
                let f = &mut r.files[at];
                f.done = f.done.max(done);
                f.total = f.total.max(total);
            }
            None if r.files.len() < MAX_JOB_FILES => {
                let at = r.files.len();
                r.file_index.insert(path.to_owned(), at);
                r.files.push(JobFile {
                    path: path.to_owned(),
                    done,
                    total,
                });
            }
            None => {}
        }
    }

    fn notify(&self) {
        self.notify_dropping(&[]);
    }

    fn notify_dropping(&self, dropped: &[JobId]) {
        let _serial = lock(&self.cell.notify_lock);
        let job = {
            let mut r = lock(&self.cell.record);
            r.notified = Some(Instant::now());
            r.job.clone()
        };
        let listener = self
            .jobs
            .0
            .listener
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if let Some(listener) = listener {
            listener(&job, dropped);
        }
    }
}

/// Owns a job until it ends: [`JobRun::finish`], or failed when dropped.
pub struct JobRun {
    handle: JobHandle,
    finished: bool,
}

impl std::ops::Deref for JobRun {
    type Target = JobHandle;

    fn deref(&self) -> &JobHandle {
        &self.handle
    }
}

impl JobRun {
    #[must_use]
    pub fn handle(&self) -> JobHandle {
        self.handle.clone()
    }

    /// Queued → running.
    pub fn start(&self) {
        {
            let mut r = lock(&self.handle.cell.record);
            if r.job.state != JobState::Queued {
                return;
            }
            r.job.state = JobState::Running;
            r.job.waiting = None;
            r.job.started_at = Some(unix_ms());
        }
        self.handle.notify();
    }

    /// Ends the job as `result` says: done, cancelled, or failed with its message.
    pub fn finish<T>(mut self, result: &Result<T, Error>) {
        let (state, error) = match result {
            Ok(_) => (JobState::Done, None),
            Err(Error::Cancelled) => (JobState::Cancelled, None),
            Err(Error::UndoesCommits(_)) => (
                JobState::Cancelled,
                Some("held, it would undo an earlier commit".into()),
            ),
            Err(e) => (JobState::Failed, Some(e.to_string())),
        };
        self.end(state, error);
    }

    fn end(&mut self, state: JobState, error: Option<String>) {
        self.finished = true;
        {
            let mut r = lock(&self.handle.cell.record);
            let step_end = match state {
                JobState::Done => StepState::Done,
                _ => StepState::Failed,
            };
            end_running_step(&mut r.job.steps, step_end);
            for s in &mut r.job.steps {
                if s.state == StepState::Pending {
                    s.state = StepState::Skipped;
                }
            }
            if let Some(message) = &error
                && state == JobState::Failed
            {
                r.log.push_back(LogLine {
                    at: unix_ms(),
                    kind: LogKind::Error,
                    text: message.clone(),
                });
            }
            r.job.state = state;
            // A cancelled job keeps the note that says why (skipped after a failure).
            r.job.error =
                error.or_else(|| r.job.error.take().filter(|_| state == JobState::Cancelled));
            r.job.waiting = None;
            r.job.ended_at = Some(unix_ms());
        }
        if state == JobState::Failed {
            FAILED.set(Some(self.handle.cell.id));
        }
        let dropped = self.handle.jobs.retire(self.handle.cell.id);
        self.handle.notify_dropping(&dropped);
    }
}

impl Drop for JobRun {
    fn drop(&mut self) {
        if !self.finished {
            self.end(JobState::Failed, Some("stopped unexpectedly".into()));
        }
    }
}

fn end_running_step(steps: &mut [Step], state: StepState) {
    for s in steps.iter_mut().filter(|s| s.state == StepState::Running) {
        s.state = state;
        s.ms = s
            .started
            .map(|t| u64::try_from(t.elapsed().as_millis()).unwrap_or(u64::MAX));
    }
}

thread_local! {
    static CURRENT: RefCell<Option<JobHandle>> = const { RefCell::new(None) };
    static FAILED: std::cell::Cell<Option<JobId>> = const { std::cell::Cell::new(None) };
}

/// The last job that ended failed on this thread since the last call, so an error can
/// name the job whose log tells it.
pub fn take_failed() -> Option<JobId> {
    FAILED.take()
}

/// The job this thread works for, if any.
#[must_use]
pub fn current() -> Option<JobHandle> {
    CURRENT.with(|c| c.borrow().clone())
}

/// Makes `job` this thread's job until the guard drops.
#[must_use]
pub fn enter(job: JobHandle) -> Entered {
    Entered(CURRENT.with(|c| c.borrow_mut().replace(job)))
}

/// Restores the thread's previous job when dropped.
pub struct Entered(Option<JobHandle>);

impl Drop for Entered {
    fn drop(&mut self) {
        let prev = self.0.take();
        CURRENT.with(|c| *c.borrow_mut() = prev);
    }
}

/// Names this thread's write job after the op-log action it records
/// ("Stage 3 files"); a network job keeps its own title.
pub(crate) fn name_write(action: &str) {
    let job = CURRENT.with(|c| c.borrow().clone());
    if let Some(job) = job {
        let renamed = {
            let mut r = lock(&job.cell.record);
            let rename = r.job.kind == JobKind::Write && r.job.title != action;
            if rename {
                action.clone_into(&mut r.job.title);
            }
            rename
        };
        if renamed {
            job.notify();
        }
    }
}

/// Adds a line to this thread's job's log, if it has one.
pub(crate) fn log(kind: LogKind, text: impl FnOnce() -> String) {
    CURRENT.with(|c| {
        if let Some(job) = c.borrow().as_ref() {
            job.log(kind, text());
        }
    });
}

/// Logs a git command line about to run, credentials redacted.
pub(crate) fn log_command(args: &[&str]) {
    log(LogKind::Command, || {
        crate::process_util::redact_credentials(&format!("git {}", args.join(" ")))
    });
}

/// Logs each non-empty line of `text`.
pub(crate) fn log_lines(kind: LogKind, text: &str) {
    if text.trim().is_empty() {
        return;
    }
    CURRENT.with(|c| {
        if let Some(job) = c.borrow().as_ref() {
            for line in text.lines().filter(|l| !l.trim().is_empty()) {
                job.log(kind, line.trim_end());
            }
        }
    });
}

/// An LFS file's progress, for this thread's job.
pub(crate) fn file(path: &str, done: u64, total: u64) {
    CURRENT.with(|c| {
        if let Some(job) = c.borrow().as_ref() {
            job.file(path, done, total);
        }
    });
}

/// A `GIT_LFS_PROGRESS` line, `before` the bytes of its file seen until now:
/// updates the file's row, and logs the file once it is complete.
pub(crate) fn lfs_file(line: &LfsProgress, before: u64) {
    file(&line.current_file, line.bytes_done, line.bytes_total);
    if line.bytes_total > 0 && line.bytes_done >= line.bytes_total && before < line.bytes_total {
        log(LogKind::Out, || {
            format!(
                "{} {}/{}  {}  {}",
                line.state,
                line.files_done,
                line.files_total,
                size(line.bytes_total),
                line.current_file
            )
        });
    }
}

/// "42.1 MB".
fn size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    #[allow(clippy::cast_precision_loss)]
    let mut v = bytes as f64;
    let mut unit = 0;
    while v >= 1000.0 && unit < UNITS.len() - 1 {
        v /= 1000.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{v:.1} {}", UNITS[unit])
    }
}

fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec() -> JobSpec {
        JobSpec::new(JobKind::Pull, "Pull origin/main").steps(&[
            "Fetch",
            "LFS files",
            "Update files",
        ])
    }

    #[test]
    fn a_job_runs_and_ends_done() {
        let jobs = Jobs::default();
        let run = jobs.add(spec());
        assert_eq!(run.state(), JobState::Queued);
        run.start();
        assert_eq!(run.state(), JobState::Running);
        let id = run.id();
        run.finish(&Ok::<(), Error>(()));
        let job = &jobs.list()[0];
        assert_eq!((job.id, job.state), (id, JobState::Done));
        assert!(job.started_at.is_some() && job.ended_at.is_some());
    }

    #[test]
    fn finish_maps_errors_to_states() {
        let jobs = Jobs::default();
        jobs.start(spec()).finish(&Err::<(), _>(Error::Cancelled));
        jobs.start(spec())
            .finish(&Err::<(), _>(Error::Refused("no".into())));
        jobs.start(spec())
            .finish(&Err::<(), _>(Error::UndoesCommits(Vec::new())));
        let list = jobs.list();
        assert_eq!(list[0].state, JobState::Cancelled);
        assert!(list[0].error.as_deref().unwrap().starts_with("held"));
        assert_eq!(list[1].state, JobState::Failed);
        assert_eq!(list[1].error.as_deref(), Some("no"));
        assert_eq!(list[2].state, JobState::Cancelled);
        assert_eq!(list[2].error, None);
    }

    #[test]
    fn a_dropped_job_ends_failed() {
        let jobs = Jobs::default();
        drop(jobs.start(spec()));
        let job = &jobs.list()[0];
        assert_eq!(job.state, JobState::Failed);
        assert_eq!(job.error.as_deref(), Some("stopped unexpectedly"));
    }

    #[test]
    fn steps_advance_skip_and_close() {
        let jobs = Jobs::default();
        let run = jobs.start(spec());
        run.step("Fetch");
        run.step("Update files");
        run.step("Update view");
        let id = run.id();
        run.finish(&Ok::<(), Error>(()));
        let steps = jobs.detail(id).unwrap().job.steps;
        let states: Vec<_> = steps.iter().map(|s| (s.name.as_str(), s.state)).collect();
        assert_eq!(
            states,
            [
                ("Fetch", StepState::Done),
                ("LFS files", StepState::Skipped),
                ("Update files", StepState::Done),
                ("Update view", StepState::Done),
            ]
        );
        assert!(steps[0].ms.is_some() && steps[1].ms.is_none());
    }

    #[test]
    fn a_failure_fails_the_running_step_and_logs_the_message() {
        let jobs = Jobs::default();
        let run = jobs.start(spec());
        run.step("Fetch");
        let id = run.id();
        run.finish(&Err::<(), _>(Error::Refused("rejected".into())));
        let d = jobs.detail(id).unwrap();
        assert_eq!(d.job.steps[0].state, StepState::Failed);
        assert_eq!(d.job.steps[2].state, StepState::Skipped);
        let last = d.log.last().unwrap();
        assert_eq!(
            (last.kind, last.text.as_str()),
            (LogKind::Error, "rejected")
        );
    }

    #[test]
    fn the_log_keeps_the_last_lines() {
        let jobs = Jobs::default();
        let run = jobs.start(spec());
        for i in 0..LOG_LINES + 5 {
            run.log(LogKind::Out, i.to_string());
        }
        let d = jobs.detail(run.id()).unwrap();
        assert_eq!(d.log.len(), LOG_LINES);
        assert_eq!(d.log_dropped, 5);
        assert_eq!(d.log[0].text, "5");
    }

    #[test]
    fn files_are_updated_in_place() {
        let jobs = Jobs::default();
        let run = jobs.start(spec());
        run.file("a.png", 10, 100);
        run.file("b.png", 0, 50);
        run.file("a.png", 100, 100);
        let files = jobs.detail(run.id()).unwrap().files;
        assert_eq!(files.len(), 2);
        assert_eq!((files[0].done, files[0].total), (100, 100));
    }

    #[test]
    fn cancel_sets_the_token_of_live_cancellable_jobs_only() {
        let jobs = Jobs::default();
        let run = jobs.start(spec());
        let write = jobs.start(JobSpec::new(JobKind::Write, "Stage").uncancellable());
        assert!(!jobs.cancel(write.id()));
        assert!(jobs.cancel(run.id()));
        assert!(run.cancel_token().is_cancelled());
        let id = run.id();
        run.finish(&Err::<(), _>(Error::Cancelled));
        assert!(!jobs.cancel(id));
        assert!(!jobs.cancel(999));
    }

    #[test]
    fn the_list_is_live_first_then_ended_newest_first() {
        let jobs = Jobs::default();
        let a = jobs.start(spec());
        let b = jobs.start(spec());
        let c = jobs.start(spec());
        let (a_id, b_id, c_id) = (a.id(), b.id(), c.id());
        a.finish(&Ok::<(), Error>(()));
        b.finish(&Ok::<(), Error>(()));
        let ids: Vec<_> = jobs.list().iter().map(|j| j.id).collect();
        assert_eq!(ids, [c_id, b_id, a_id]);
        jobs.dismiss(&[b_id, c_id]);
        let ids: Vec<_> = jobs.list().iter().map(|j| j.id).collect();
        assert_eq!(ids, [c_id, a_id], "a live job can't be dismissed");
        jobs.clear_ended();
        assert_eq!(jobs.list().len(), 1);
        drop(c);
    }

    #[test]
    fn ended_jobs_are_capped_but_your_failures_stay() {
        use history::{KEEP_BACKGROUND, KEEP_USER};

        let jobs = Jobs::default();
        jobs.start(JobSpec::new(JobKind::Push, "Push main"))
            .finish(&Err::<(), _>(Error::Read("rejected".into())));
        jobs.start(spec().background())
            .finish(&Err::<(), _>(Error::Read("offline".into())));
        for _ in 0..KEEP_USER + 3 {
            jobs.start(spec()).finish(&Ok::<(), Error>(()));
        }
        for _ in 0..KEEP_BACKGROUND + 3 {
            jobs.start(spec().background()).finish(&Ok::<(), Error>(()));
        }
        let list = jobs.list();
        assert_eq!(list.len(), KEEP_USER + KEEP_BACKGROUND + 1);
        assert_eq!(
            list.last().unwrap().title,
            "Push main",
            "the pinned failure stays"
        );
        assert_eq!(
            list.iter().filter(|j| j.background).count(),
            KEEP_BACKGROUND
        );
    }

    #[test]
    fn the_history_round_trips_through_disk() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("jobs.json");
        {
            let jobs = Jobs::default();
            jobs.keep_history(path.clone());
            let run = jobs.start(JobSpec::new(JobKind::Push, "Push main").steps(&["Push"]));
            run.log(LogKind::Command, "git push");
            for i in 0..history::LOG_LINES_SAVED + 10 {
                run.log(LogKind::Out, format!("line {i}"));
            }
            run.file("a.psd", 5, 10);
            run.finish(&Err::<(), _>(Error::Read("rejected".into())));
            jobs.start(spec()).finish(&Ok::<(), Error>(()));
            // Dropped unfinished: ends failed, but it's a background one, so not pinned.
            drop(jobs.start(spec().background()));
            let until = Instant::now() + Duration::from_secs(5);
            while !path.exists() {
                assert!(Instant::now() < until, "the history was never written");
                std::thread::sleep(Duration::from_millis(20));
            }
            std::thread::sleep(SAVE_AFTER * 3);
        }

        let jobs = Jobs::default();
        let mine = jobs.start(spec());
        jobs.keep_history(path.clone());
        let list = jobs.list();
        assert_eq!(list.len(), 4, "{list:?}");
        assert_eq!(list[0].id, mine.id());
        assert!(list[1].background);
        assert_eq!(list[3].title, "Push main");
        assert_eq!(list[3].state, JobState::Failed);
        assert_eq!(list[3].repo, None);
        assert!(list[1..].iter().all(|j| j.id != mine.id()));
        let detail = jobs.detail(list[3].id).unwrap();
        assert_eq!(detail.log.len(), history::LOG_LINES_SAVED);
        assert_eq!(detail.log.last().unwrap().kind, LogKind::Error);
        assert_eq!(detail.files.len(), 1);
        drop(mine);
    }

    #[test]
    fn the_taskbar_follows_your_transfers_only() {
        let jobs = Jobs::default();
        let write = jobs.start(JobSpec::new(JobKind::Write, "Stage"));
        let auto = jobs.start(spec().background());
        assert_eq!(jobs.taskbar(), Taskbar::Idle);
        let queued = jobs.add(JobSpec::new(JobKind::Push, "Push"));
        assert_eq!(jobs.taskbar(), Taskbar::Busy);
        queued.start();
        let fetch = jobs.start(spec());
        let counted = |percent| Progress {
            percent,
            total: 100,
            done: u64::from(percent),
            ..Progress::step("Receiving objects")
        };
        fetch.progress(&counted(40));
        queued.progress(&counted(80));
        // Throttled progress still lands in the record.
        assert_eq!(jobs.taskbar(), Taskbar::Percent(60));
        queued.progress(&Progress::step("Update view"));
        assert_eq!(jobs.taskbar(), Taskbar::Percent(40));
        for run in [write, auto, queued, fetch] {
            run.finish(&Ok::<(), Error>(()));
        }
        assert_eq!(jobs.taskbar(), Taskbar::Idle);
    }

    #[test]
    fn the_history_forgets_what_is_older_than_a_week_unless_pinned() {
        use history::{KEEP_MS, keep};

        let now = 10 * KEEP_MS;
        let ended = |state, background, ago: u64| Job {
            id: 1,
            repo: None,
            root: None,
            kind: JobKind::Fetch,
            title: String::new(),
            background,
            cancellable: true,
            state,
            waiting: None,
            steps: Vec::new(),
            progress: None,
            error: None,
            queued_at: 0,
            started_at: None,
            ended_at: Some(now - ago),
        };
        let jobs = [
            ended(JobState::Done, false, 1_000),
            ended(JobState::Done, false, KEEP_MS + 1),
            ended(JobState::Failed, false, KEEP_MS * 3),
            ended(JobState::Failed, true, KEEP_MS + 1),
        ];
        assert_eq!(
            keep(&jobs.iter().collect::<Vec<_>>(), now),
            [true, false, true, false]
        );
    }

    #[test]
    fn the_listener_hears_adds_state_and_steps_but_throttled_progress() {
        let jobs = Jobs::default();
        let heard = Arc::new(Mutex::new(Vec::new()));
        let h = heard.clone();
        jobs.set_listener(move |job, _| lock(&h).push((job.state, job.progress.is_some())));
        let run = jobs.add(spec());
        run.start();
        run.step("Fetch");
        run.progress(&Progress::step("Counting"));
        run.progress(&Progress::step("Counting"));
        run.finish(&Ok::<(), Error>(()));
        let heard = lock(&heard).clone();
        assert_eq!(heard.first(), Some(&(JobState::Queued, false)));
        assert_eq!(heard.last().map(|h| h.0), Some(JobState::Done));
        assert_eq!(
            heard
                .iter()
                .filter(|h| h.0 == JobState::Running && h.1)
                .count(),
            0,
            "progress right after a step change waits for the throttle"
        );
    }

    #[test]
    fn a_failed_job_is_named_once_on_its_thread() {
        let jobs = Jobs::default();
        take_failed();
        jobs.add(spec()).finish(&Ok::<(), Error>(()));
        assert_eq!(take_failed(), None);
        let run = jobs.add(spec());
        let id = run.id();
        run.finish(&Err::<(), _>(Error::Refused("rejected".into())));
        assert_eq!(take_failed(), Some(id));
        assert_eq!(take_failed(), None);
    }

    #[test]
    fn the_listener_hears_which_ended_jobs_dropped_out() {
        let jobs = Jobs::default();
        let dropped = Arc::new(Mutex::new(Vec::new()));
        let d = dropped.clone();
        jobs.set_listener(move |_, gone| lock(&d).extend_from_slice(gone));
        let mut ids = Vec::new();
        for _ in 0..=history::KEEP_BACKGROUND {
            let mut background = spec();
            background.background = true;
            let run = jobs.add(background);
            ids.push(run.id());
            run.finish(&Ok::<(), Error>(()));
        }
        assert_eq!(*lock(&dropped), [ids[0]], "the oldest background job");
        assert!(jobs.list().iter().all(|j| j.id != ids[0]));
    }

    #[test]
    fn the_thread_job_logs_and_is_restored() {
        let jobs = Jobs::default();
        let outer = jobs.start(spec());
        let inner = jobs.start(spec());
        log(LogKind::Out, || "nobody".into());
        {
            let _o = enter(outer.handle());
            log_command(&["fetch", "https://user:secret@host/repo.git"]);
            {
                let _i = enter(inner.handle());
                log_lines(LogKind::Out, "a\n\n b \n");
                file("x.bin", 1, 2);
            }
            log(LogKind::Out, || "back".into());
        }
        assert!(current().is_none());
        let o = jobs.detail(outer.id()).unwrap();
        let texts: Vec<_> = o.log.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(texts.len(), 2);
        assert!(!texts[0].contains("secret"), "{}", texts[0]);
        assert_eq!(texts[1], "back");
        let i = jobs.detail(inner.id()).unwrap();
        let texts: Vec<_> = i.log.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(texts, ["a", " b"]);
        assert_eq!(i.files.len(), 1);
    }

    #[test]
    fn ended_job_ignores_late_updates_and_flushes_history_on_drop() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("jobs.json");
        let events = Arc::new(Mutex::new(Vec::<JobState>::new()));
        {
            let jobs = Jobs::default();
            jobs.keep_history(path.clone());
            let seen = events.clone();
            jobs.set_listener(move |j, _| lock(&seen).push(j.state));
            let run = jobs.start(spec());
            let handle = run.handle();
            let id = run.id();
            run.finish(&Ok::<(), Error>(()));

            let count_before = lock(&events).len();
            handle.progress(&Progress::uncancellable_step("late"));
            handle.waiting(Some("late".into()));
            handle.step("late");
            handle.log(LogKind::Out, "late");
            assert_eq!(lock(&events).len(), count_before);
            assert_eq!(jobs.state_of(id), Some(JobState::Done));
            assert!(jobs.detail(id).unwrap().log.is_empty());
        }
        assert!(
            path.is_file(),
            "dropping Jobs must flush history immediately"
        );
        let saved = history::load(&path, unix_ms());
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].job.state, JobState::Done);
    }
}
