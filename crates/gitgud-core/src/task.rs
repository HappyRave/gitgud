use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::io::Read;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant, SystemTime};

use serde::Serialize;

use crate::cli::{GitCli, command_error, failure_message, redact_credentials};
use crate::job::ProcessTree;
use crate::jobs::LogKind;
use crate::repo::{Error, Repo, read_err};

/// How often a running task checks whether it was cancelled.
const POLL: Duration = Duration::from_millis(25);

/// Shared flag that stops a running task; cheap to clone.
#[derive(Debug, Clone, Default)]
pub struct Cancel {
    flag: Arc<AtomicBool>,
    parent: Option<Arc<Cancel>>,
}

impl Cancel {
    pub fn cancel(&self) {
        self.flag.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.flag.load(Ordering::SeqCst) || self.parent.as_ref().is_some_and(|p| p.is_cancelled())
    }

    /// Creates a child cancel token that also triggers when `self` is cancelled,
    /// while cancelling the child does not cancel `self`.
    #[must_use]
    pub fn child(&self) -> Self {
        Self {
            flag: Arc::default(),
            parent: Some(Arc::new(self.clone())),
        }
    }

    /// Whether `other` is a clone of this token.
    pub fn same(&self, other: &Cancel) -> bool {
        Arc::ptr_eq(&self.flag, &other.flag)
    }
}

/// One progress line from git, e.g. `Receiving objects:  45% (450/1000)`, or a
/// step with nothing to count yet (`total` 0).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Progress {
    pub phase: String,
    pub percent: u8,
    pub done: u64,
    pub total: u64,
    /// Bytes moved so far, for downloads that know them.
    pub bytes: Option<ByteProgress>,
    pub cancellable: bool,
}

impl Progress {
    /// A step that has started but has nothing to count.
    pub fn step(phase: &str) -> Self {
        Self {
            phase: phase.to_owned(),
            percent: 0,
            done: 0,
            total: 0,
            bytes: None,
            cancellable: true,
        }
    }

    /// An integration step where cancelling is disabled in the UI.
    pub fn uncancellable_step(phase: &str) -> Self {
        Self {
            cancellable: false,
            ..Self::step(phase)
        }
    }
}

/// Bytes downloaded out of `total` (0 when unknown), with the recent speed and
/// the time left at that speed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ByteProgress {
    pub done: u64,
    pub total: u64,
    pub per_sec: u64,
    pub eta_secs: Option<u64>,
}

/// How long [`Rate`] looks back.
const RATE_WINDOW: Duration = Duration::from_secs(5);

/// Download speed over the last few seconds.
#[derive(Debug, Default)]
pub struct Rate {
    samples: VecDeque<(Instant, u64)>,
}

impl Rate {
    /// Records `done` bytes at `now`; returns bytes per second once a second of
    /// samples exists.
    pub fn sample(&mut self, now: Instant, done: u64) -> Option<u64> {
        self.samples.push_back((now, done));
        while self
            .samples
            .front()
            .is_some_and(|(t, _)| now.duration_since(*t) > RATE_WINDOW)
        {
            self.samples.pop_front();
        }
        let (first_at, first) = *self.samples.front()?;
        let span = now.duration_since(first_at).as_secs_f64();
        if span < 1.0 {
            return None;
        }
        Some(((done.saturating_sub(first)) as f64 / span) as u64)
    }

    /// `done` of `total` at `now`, with speed and time left.
    pub fn progress(&mut self, now: Instant, done: u64, total: u64) -> ByteProgress {
        let per_sec = self.sample(now, done);
        let eta_secs = match per_sec {
            Some(rate) if rate > 0 && total >= done => Some((total - done).div_ceil(rate)),
            _ => None,
        };
        ByteProgress {
            done,
            total,
            per_sec: per_sec.unwrap_or(0),
            eta_secs,
        }
    }
}

/// How often an LFS download reports its bytes.
const BYTES_EVERY: Duration = Duration::from_millis(250);

/// The state of a `git lfs fetch`: files from its meter, bytes from its
/// `GIT_LFS_PROGRESS` lines (one per file, bytes of that file so far).
#[derive(Debug)]
pub struct LfsDownload {
    files_done: u64,
    files_total: u64,
    bytes_total: u64,
    per_file: HashMap<String, u64>,
    rate: Rate,
    last_report: Option<Instant>,
}

impl LfsDownload {
    /// A download of `files` files and `bytes` bytes (0 when unknown).
    pub fn new(files: u64, bytes: u64) -> Self {
        Self {
            files_done: 0,
            files_total: files,
            bytes_total: bytes,
            per_file: HashMap::new(),
            rate: Rate::default(),
            last_report: None,
        }
    }

    /// A meter line: `done` of `total` files.
    pub fn meter(&mut self, done: u64, total: u64) {
        self.files_done = done;
        if self.files_total == 0 {
            self.files_total = total;
        }
    }

    /// A `GIT_LFS_PROGRESS` line.
    pub fn file(&mut self, line: &crate::clone::LfsProgress) {
        let seen = self.per_file.entry(line.current_file.clone()).or_default();
        let before = *seen;
        *seen = (*seen).max(line.bytes_done);
        crate::jobs::lfs_file(line, before);
    }

    /// Whether a byte update is worth sending at `now`.
    pub fn due(&self, now: Instant) -> bool {
        self.last_report
            .is_none_or(|at| now.duration_since(at) >= BYTES_EVERY)
    }

    /// The download as it stands at `now`.
    pub fn progress(&mut self, now: Instant) -> Progress {
        self.last_report = Some(now);
        let done = self.per_file.values().sum::<u64>();
        let bytes = self.rate.progress(now, done, self.bytes_total);
        let percent = if self.bytes_total > 0 {
            percent_of(done, self.bytes_total)
        } else {
            percent_of(self.files_done, self.files_total)
        };
        Progress {
            phase: "Downloading LFS files".to_owned(),
            percent,
            done: self.files_done,
            total: self.files_total,
            bytes: Some(bytes),
            cancellable: true,
        }
    }

    /// The download once git-lfs succeeded: everything is in.
    pub fn finished(&mut self, now: Instant) -> Progress {
        self.files_done = self.files_total;
        let mut done = self.progress(now);
        done.percent = 100;
        if let Some(bytes) = done.bytes.as_mut() {
            bytes.done = bytes.done.max(bytes.total);
            bytes.eta_secs = Some(0);
        }
        done
    }
}

fn percent_of(done: u64, total: u64) -> u8 {
    if total == 0 {
        return 0;
    }
    u8::try_from((done.saturating_mul(100) / total).min(100)).unwrap_or(100)
}

/// State of a `git lfs pre-push` upload parsed from `GIT_LFS_PROGRESS` lines.
#[derive(Debug, Default)]
pub(crate) struct LfsUpload {
    files_done: u64,
    files_total: u64,
    per_file: HashMap<String, (u64, u64)>,
    rate: Rate,
    last_report: Option<Instant>,
}

impl LfsUpload {
    /// Records one `GIT_LFS_PROGRESS` line; returns `true` when it is an `"upload"` line.
    pub(crate) fn file(&mut self, line: &crate::clone::LfsProgress) -> bool {
        if line.state != "upload" {
            return false;
        }
        self.files_done = self.files_done.max(line.files_done);
        self.files_total = self.files_total.max(line.files_total);
        let entry = self.per_file.entry(line.current_file.clone()).or_default();
        crate::jobs::lfs_file(line, entry.0);
        entry.0 = entry.0.max(line.bytes_done);
        entry.1 = entry.1.max(line.bytes_total);
        true
    }

    pub(crate) fn due(&self, now: Instant) -> bool {
        self.last_report
            .is_none_or(|at| now.duration_since(at) >= BYTES_EVERY)
    }

    pub(crate) fn progress(&mut self, now: Instant) -> Progress {
        self.last_report = Some(now);
        let bytes_done: u64 = self.per_file.values().map(|(d, _)| *d).sum();
        let bytes_total: u64 =
            if self.files_total > 0 && self.per_file.len() as u64 >= self.files_total {
                self.per_file.values().map(|(_, t)| *t).sum()
            } else {
                0
            };
        let bytes = self.rate.progress(now, bytes_done, bytes_total);
        let percent = if bytes_total > 0 {
            percent_of(bytes_done, bytes_total)
        } else {
            percent_of(self.files_done, self.files_total)
        };
        Progress {
            phase: "Uploading LFS files".to_owned(),
            percent,
            done: self.files_done,
            total: self.files_total,
            bytes: Some(bytes),
            cancellable: true,
        }
    }
}

/// Parses git's `--progress` lines, with or without the `remote: ` prefix.
pub fn parse_progress(line: &str) -> Option<Progress> {
    let line = line.trim().strip_prefix("remote:").unwrap_or(line).trim();
    let (phase, rest) = line.split_once(':')?;
    let rest = rest.trim_start();
    let (percent, rest) = rest.split_once('%')?;
    let percent: u8 = percent.trim().parse().ok().filter(|p| *p <= 100)?;
    let counts = rest.trim_start().strip_prefix('(')?;
    let (counts, _) = counts.split_once(')')?;
    let (done, total) = counts.split_once('/')?;
    Some(Progress {
        phase: phase.trim().to_owned(),
        percent,
        done: done.trim().parse().ok()?,
        total: total.trim().parse().ok()?,
        bytes: None,
        cancellable: true,
    })
}

/// Sweeping phase shown right after a `100%, done.` counter line when git still
/// has synchronous post-counter work (remote hooks/unpack, ref updates, checkout hooks).
pub(crate) fn tail_step_after(raw_line: &str, parsed: &Progress) -> Option<Progress> {
    if parsed.percent != 100 || !raw_line.trim_end().ends_with("done.") {
        return None;
    }
    match parsed.phase.as_str() {
        "Writing objects" => Some(Progress::step("Waiting for remote")),
        "Resolving deltas" => Some(Progress::step("Updating refs")),
        "Updating files" => Some(Progress::uncancellable_step("Finishing checkout")),
        _ => None,
    }
}

impl GitCli {
    /// Runs `git <args>` with `--progress` output parsed into `on_progress`, and
    /// kills git and every process it started when `cancel` is set.
    ///
    /// # Errors
    /// [`Error::Cancelled`] after a cancel, [`Error::Command`] when git fails.
    pub fn run_with_progress(
        &self,
        cwd: &Path,
        args: &[&str],
        on_progress: &mut dyn FnMut(Progress),
        cancel: &Cancel,
    ) -> Result<String, Error> {
        run_progress(self.command(cwd, args), args, on_progress, cancel)
    }

    /// Runs `git push <args>` with both git stderr `--progress` and `GIT_LFS_PROGRESS`
    /// upload tracking during `pre-push`.
    pub(crate) fn run_push_with_progress(
        &self,
        cwd: &Path,
        args: &[&str],
        on_progress: &mut dyn FnMut(Progress),
        cancel: &Cancel,
    ) -> Result<String, Error> {
        let file = crate::clone::TempProgressFile::create()?;
        let mut cmd = self.command(cwd, args);
        cmd.env("GIT_LFS_PROGRESS", &file.path);
        let mut tail = crate::clone::LfsTail::open(&file.path);
        let upload = RefCell::new(LfsUpload::default());
        let report = RefCell::new(on_progress);
        let mut on_meter = |p: Progress| {
            (report.borrow_mut())(p);
        };
        let mut tick = || {
            let lines = tail.poll_all();
            if lines.is_empty() {
                return;
            }
            let mut u = upload.borrow_mut();
            let prev_done = u.files_done;
            let mut saw_upload = false;
            for line in &lines {
                saw_upload |= u.file(line);
            }
            let now = Instant::now();
            if saw_upload && (u.files_done > prev_done || u.due(now)) {
                (report.borrow_mut())(u.progress(now));
            }
        };
        run_meter(cmd, Meter::Stderr, args, &mut on_meter, &mut tick, cancel)
    }

    /// As [`GitCli::run_background`], killed with every process it started when
    /// `cancel` is set.
    ///
    /// # Errors
    /// As [`GitCli::run_with_progress`].
    pub fn run_background_cancellable(
        &self,
        cwd: &Path,
        args: &[&str],
        cancel: &Cancel,
    ) -> Result<String, Error> {
        let mut cmd = self.command(cwd, args);
        crate::cli::non_interactive(&mut cmd, cwd);
        run_progress(cmd, args, &mut |_| {}, cancel)
    }

    /// Runs `git <args>` with `stdin` fed on a worker thread, stdout discarded,
    /// and `GIT_LFS_PROGRESS` reported via `on_progress`, cancellable via `cancel`.
    ///
    /// # Errors
    /// [`Error::Cancelled`] after a cancel, [`Error::Command`] when git fails.
    pub(crate) fn run_lfs_smudge_with_progress(
        &self,
        cwd: &Path,
        args: &[&str],
        stdin: &[u8],
        size: u64,
        on_progress: &mut dyn FnMut(Progress),
        cancel: &Cancel,
    ) -> Result<(), Error> {
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        let mut download = LfsDownload::new(1, size);
        on_progress(download.progress(Instant::now()));

        let file = crate::clone::TempProgressFile::create()?;
        let mut cmd = self.command(cwd, args);
        cmd.env("GIT_LFS_SKIP_SMUDGE", "0")
            .env("GIT_LFS_FORCE_PROGRESS", "1")
            .env("GIT_LFS_PROGRESS", &file.path)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped());

        let mut tree =
            ProcessTree::spawn(&mut cmd).map_err(|e| command_error(args, e.to_string()))?;
        let mut stdin_pipe = tree.child.stdin.take().expect("stdin is piped");
        let stderr = tree.child.stderr.take().expect("stderr is piped");
        let input = stdin.to_vec();
        let writer = std::thread::spawn(move || {
            let _ = std::io::Write::write_all(&mut stdin_pipe, &input);
        });
        let err_reader = std::thread::spawn(move || {
            let mut buf = Vec::new();
            let mut stderr = stderr;
            let _ = stderr.read_to_end(&mut buf);
            buf
        });

        let mut tail = crate::clone::LfsTail::open(&file.path);
        loop {
            if cancel.is_cancelled() {
                tree.kill();
                let _ = tree.child.wait();
                let _ = writer.join();
                let _ = err_reader.join();
                return Err(Error::Cancelled);
            }
            for line in &tail.poll_all() {
                download.file(line);
            }
            let now = Instant::now();
            if download.due(now) {
                on_progress(download.progress(now));
            }
            match tree
                .child
                .try_wait()
                .map_err(|e| command_error(args, e.to_string()))?
            {
                Some(status) => {
                    let _ = writer.join();
                    let stderr_bytes = err_reader.join().unwrap_or_default();
                    if status.success() {
                        on_progress(download.finished(Instant::now()));
                        return Ok(());
                    }
                    return Err(command_error(
                        args,
                        failure_message("", &String::from_utf8_lossy(&stderr_bytes)),
                    ));
                }
                None => std::thread::sleep(POLL),
            }
        }
    }
}

/// Where a command draws its progress meter: git uses stderr, a forced
/// git-lfs meter stdout.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Meter {
    Stderr,
    Stdout,
}

pub(crate) fn run_progress(
    cmd: std::process::Command,
    args: &[&str],
    on_progress: &mut dyn FnMut(Progress),
    cancel: &Cancel,
) -> Result<String, Error> {
    run_meter(cmd, Meter::Stderr, args, on_progress, &mut || {}, cancel)
}

/// Sends `stream`'s lines to `tx`, split on `\r` too: a meter rewrites one line.
fn send_lines(mut stream: impl Read, tx: &mpsc::Sender<String>) {
    let mut buf = [0u8; 4096];
    let mut line = Vec::new();
    loop {
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                for &b in &buf[..n] {
                    if b == b'\r' || b == b'\n' {
                        if !line.is_empty() {
                            let _ = tx.send(String::from_utf8_lossy(&line).into_owned());
                            line.clear();
                        }
                    } else {
                        line.push(b);
                    }
                }
            }
        }
    }
    if !line.is_empty() {
        let _ = tx.send(String::from_utf8_lossy(&line).into_owned());
    }
}

fn run_meter(
    mut cmd: std::process::Command,
    meter: Meter,
    args: &[&str],
    on_progress: &mut dyn FnMut(Progress),
    tick: &mut dyn FnMut(),
    cancel: &Cancel,
) -> Result<String, Error> {
    if cancel.is_cancelled() {
        return Err(Error::Cancelled);
    }
    let mut tree = ProcessTree::spawn(&mut cmd).map_err(|e| command_error(args, e.to_string()))?;
    let stdout = tree.child.stdout.take().expect("stdout is piped");
    let stderr = tree.child.stderr.take().expect("stderr is piped");

    let (tx, rx) = mpsc::channel::<String>();
    let (lines, mut rest): (Box<dyn Read + Send>, Box<dyn Read + Send>) = match meter {
        Meter::Stderr => (Box::new(stderr), Box::new(stdout)),
        Meter::Stdout => (Box::new(stdout), Box::new(stderr)),
    };
    let err_reader = std::thread::spawn(move || send_lines(lines, &tx));
    let out_reader = std::thread::spawn(move || {
        let mut out = Vec::new();
        let _ = rest.read_to_end(&mut out);
        out
    });

    let mut messages = Vec::new();
    let mut handle_line =
        |line: String, on_progress: &mut dyn FnMut(Progress)| match parse_progress(&line) {
            Some(p) => {
                // A meter rewrites its line: the log keeps only the finished one.
                if line.trim_end().ends_with("done.") {
                    crate::jobs::log(LogKind::Out, || line.trim().to_owned());
                }
                let tail = tail_step_after(&line, &p);
                on_progress(p);
                if let Some(step) = tail {
                    on_progress(step);
                }
            }
            None => {
                crate::jobs::log(LogKind::Out, || redact_credentials(line.trim_end()));
                messages.push(line);
            }
        };
    let mut exited: Option<(std::process::ExitStatus, Instant)> = None;
    let mut disconnected = false;
    loop {
        if cancel.is_cancelled() {
            tree.kill();
            let _ = tree.child.wait();
            return Err(Error::Cancelled);
        }
        match rx.recv_timeout(POLL) {
            Ok(line) => handle_line(line, on_progress),
            Err(RecvTimeoutError::Timeout) => {
                if exited.is_none()
                    && let Some(status) = tree
                        .child
                        .try_wait()
                        .map_err(|e| command_error(args, e.to_string()))?
                {
                    exited = Some((status, Instant::now()));
                }
                if exited
                    .as_ref()
                    .is_some_and(|(_, at)| at.elapsed() >= Duration::from_millis(200))
                {
                    break;
                }
            }
            Err(RecvTimeoutError::Disconnected) => {
                disconnected = true;
                break;
            }
        }
        tick();
    }
    let status = match exited {
        Some((status, _)) => status,
        None => tree
            .child
            .wait()
            .map_err(|e| command_error(args, e.to_string()))?,
    };
    let rest = if disconnected {
        let _ = err_reader.join();
        String::from_utf8_lossy(&out_reader.join().unwrap_or_default()).into_owned()
    } else {
        while let Ok(line) = rx.try_recv() {
            handle_line(line, on_progress);
        }
        tick();
        let rest_bytes = if out_reader.is_finished() {
            out_reader.join().unwrap_or_default()
        } else {
            Vec::new()
        };
        // A detached grandchild may still hold the pipe handle: do not block on err_reader.
        String::from_utf8_lossy(&rest_bytes).into_owned()
    };
    crate::jobs::log_lines(LogKind::Out, &redact_credentials(&rest));
    if !status.success() {
        crate::jobs::log(LogKind::Out, || match status.code() {
            Some(code) => format!("exit {code}"),
            None => "git was killed".to_owned(),
        });
    }
    let lines = messages.join("\n");
    let (stdout, stderr) = match meter {
        Meter::Stderr => (rest, lines),
        Meter::Stdout => (lines, rest),
    };
    if status.success() {
        return Ok(stdout);
    }
    Err(command_error(args, failure_message(&stdout, &stderr)))
}

impl Repo {
    /// `git fetch --all` (with `--prune` when `prune`), with progress and cancel.
    /// A cancelled fetch's partial pack files are removed.
    ///
    /// # Errors
    /// [`Error::Cancelled`], or [`Error::Command`] with git's message (no
    /// network, credentials refused...).
    pub fn fetch(
        &self,
        git: &GitCli,
        prune: bool,
        on_progress: &mut dyn FnMut(Progress),
        cancel: &Cancel,
    ) -> Result<(), Error> {
        self.fetch_remote(git, None, prune, on_progress, cancel)
    }

    /// Fetches `remote` (or `--all` when `None`), with progress and cancel.
    ///
    /// # Errors
    /// [`Error::Cancelled`], or [`Error::Command`] with git's message.
    pub fn fetch_remote(
        &self,
        git: &GitCli,
        remote: Option<&str>,
        prune: bool,
        on_progress: &mut dyn FnMut(Progress),
        cancel: &Cancel,
    ) -> Result<(), Error> {
        let remote = remote
            .map(|r| crate::branches::reject_option_like(r, "remote"))
            .transpose()?;
        let started = SystemTime::now();
        let mut args = vec!["-c", "maintenance.auto=false", "-c", "gc.auto=0", "fetch"];
        if prune {
            args.push("--prune");
        }
        args.push("--progress");
        if let Some(r) = remote {
            args.extend(["--end-of-options", r]);
        } else {
            args.push("--all");
        }
        let result = git.run_with_progress(self.root(), &args, on_progress, cancel);
        if matches!(result, Err(Error::Cancelled)) {
            self.remove_partial_packs(started);
        }
        result.map(drop)
    }

    /// Downloads from `remote` the LFS objects `rev`'s files need (git-lfs's
    /// `lfs.fetchinclude` / `lfs.fetchexclude` apply), several at a time, so a
    /// checkout of `rev` copies them from `.git/lfs` instead of fetching each one
    /// as it writes the file. Does nothing when `rev`'s `.gitattributes` names no
    /// LFS filter. `quiet` never asks for credentials.
    ///
    /// # Errors
    /// [`Error::Cancelled`], or [`Error::Command`] with git-lfs's message.
    pub fn fetch_lfs(
        &self,
        git: &GitCli,
        remote: &str,
        rev: &str,
        quiet: bool,
        on_progress: &mut dyn FnMut(Progress),
        cancel: &Cancel,
    ) -> Result<(), Error> {
        let remote = crate::branches::reject_option_like(remote, "remote")?;
        let rev = crate::branches::reject_option_like(rev, "revision")?;
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        if !self.uses_lfs_at(rev)? {
            return Ok(());
        }
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        on_progress(Progress::step("Checking LFS files"));
        let planned = self.lfs_to_fetch(git, remote, rev, quiet, cancel)?;
        if planned.is_some_and(|(files, _)| files == 0) {
            return Ok(());
        }
        self.run_lfs_fetch(
            git,
            LfsFetchSpec {
                remote,
                rev,
                quiet,
                planned,
            },
            on_progress,
            cancel,
        )
    }

    /// Pull/prefetch variant of [`Repo::fetch_lfs`]: diffs `HEAD` against `rev` in-process
    /// to skip spawning `git-lfs` when zero missing LFS pointers changed, and skips
    /// `git lfs fetch --dry-run` unless `lfs.fetchinclude` or `lfs.fetchexclude` is set.
    ///
    /// # Errors
    /// [`Error::Cancelled`], or [`Error::Command`] with git-lfs's message.
    pub fn fetch_lfs_for_pull(
        &self,
        git: &GitCli,
        remote: &str,
        rev: &str,
        quiet: bool,
        on_progress: &mut dyn FnMut(Progress),
        cancel: &Cancel,
    ) -> Result<(), Error> {
        let remote = crate::branches::reject_option_like(remote, "remote")?;
        let rev = crate::branches::reject_option_like(rev, "revision")?;
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        let (files, bytes) = self.missing_lfs_between(Some("HEAD"), rev)?;
        if files == 0 {
            return Ok(());
        }
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        if self.has_lfs_fetch_filters() {
            on_progress(Progress::step("Checking LFS files"));
            let planned = self.lfs_to_fetch(git, remote, rev, quiet, cancel)?;
            if planned.is_some_and(|(f, _)| f == 0) {
                return Ok(());
            }
            return self.run_lfs_fetch(
                git,
                LfsFetchSpec {
                    remote,
                    rev,
                    quiet,
                    planned,
                },
                on_progress,
                cancel,
            );
        }
        self.run_lfs_fetch(
            git,
            LfsFetchSpec {
                remote,
                rev,
                quiet,
                planned: Some((files, bytes)),
            },
            on_progress,
            cancel,
        )
    }

    fn has_lfs_fetch_filters(&self) -> bool {
        let repo = self.gix();
        let cfg = repo.config_snapshot();
        let non_empty = |key: &str| {
            cfg.string(key)
                .is_some_and(|v| !v.to_string().trim().is_empty())
        };
        non_empty("lfs.fetchinclude") || non_empty("lfs.fetchexclude")
    }

    /// Counts distinct unhydrated LFS pointers added or modified between `from_rev`
    /// (`None` or unborn HEAD = empty tree) and `to_rev`, returning `(files, bytes)`.
    pub(crate) fn missing_lfs_between(
        &self,
        from_rev: Option<&str>,
        to_rev: &str,
    ) -> Result<(u64, u64), Error> {
        use gix::object::tree::diff::ChangeDetached;

        let repo = self.gix();
        let new_tree = repo
            .rev_parse_single(to_rev)
            .map_err(read_err)?
            .object()
            .map_err(read_err)?
            .peel_to_commit()
            .map_err(read_err)?
            .tree()
            .map_err(read_err)?;
        let old_tree = match from_rev {
            None => repo.empty_tree(),
            Some("HEAD") => match repo.head_tree() {
                Ok(t) => t,
                Err(_) if repo.head().map_err(read_err)?.is_unborn() => repo.empty_tree(),
                Err(e) => return Err(read_err(e)),
            },
            Some(rev) => repo
                .rev_parse_single(rev)
                .map_err(read_err)?
                .object()
                .map_err(read_err)?
                .peel_to_commit()
                .map_err(read_err)?
                .tree()
                .map_err(read_err)?,
        };
        let changes = repo
            .diff_tree_to_tree(
                &old_tree,
                &new_tree,
                gix::diff::Options::default().with_rewrites(None),
            )
            .map_err(read_err)?;
        let mut seen = std::collections::HashSet::new();
        let mut files = 0u64;
        let mut bytes = 0u64;
        for change in changes {
            let (id, entry_mode) = match change {
                ChangeDetached::Addition { id, entry_mode, .. }
                | ChangeDetached::Modification { id, entry_mode, .. } => (id, entry_mode),
                _ => continue,
            };
            if !entry_mode.is_blob() {
                continue;
            }
            let Ok(header) = repo.find_header(id) else {
                continue;
            };
            if header.size() > 512 {
                continue;
            }
            let blob = repo.find_blob(id).map_err(read_err)?;
            if let Some((oid, size)) = crate::lfs::parse_lfs_pointer(&blob.data)
                && !crate::lfs::lfs_is_hydrated(self, &oid)
                && seen.insert(oid)
            {
                files += 1;
                bytes += size;
            }
        }
        Ok((files, bytes))
    }

    fn run_lfs_fetch(
        &self,
        git: &GitCli,
        spec: LfsFetchSpec<'_>,
        on_progress: &mut dyn FnMut(Progress),
        cancel: &Cancel,
    ) -> Result<(), Error> {
        let LfsFetchSpec {
            remote,
            rev,
            quiet,
            planned,
        } = spec;
        let (files, bytes) = planned.unwrap_or((0, 0));
        let download = RefCell::new(LfsDownload::new(files, bytes));
        on_progress(download.borrow_mut().progress(Instant::now()));

        let file = crate::clone::TempProgressFile::create()?;
        let args = ["lfs", "fetch", remote, rev];
        let mut cmd = git.command(self.root(), &args);
        // git-lfs draws its meter only on a terminal otherwise, and then on stdout.
        cmd.env("GIT_LFS_FORCE_PROGRESS", "1");
        cmd.env("GIT_LFS_PROGRESS", &file.path);
        if quiet {
            crate::cli::non_interactive(&mut cmd, self.root());
        }
        let mut tail = crate::clone::LfsTail::open(&file.path);
        let report = RefCell::new(on_progress);
        let mut on_meter = |p: Progress| {
            let mut d = download.borrow_mut();
            d.meter(p.done, p.total);
            (report.borrow_mut())(d.progress(Instant::now()));
        };
        let mut tick = || {
            let lines = tail.poll_all();
            let mut d = download.borrow_mut();
            for line in &lines {
                d.file(line);
            }
            let now = Instant::now();
            if !lines.is_empty() && d.due(now) {
                (report.borrow_mut())(d.progress(now));
            }
        };
        run_meter(cmd, Meter::Stdout, &args, &mut on_meter, &mut tick, cancel)?;
        let done = download.borrow_mut().finished(Instant::now());
        (report.borrow_mut())(done);
        Ok(())
    }

    /// How many LFS files `git lfs fetch <remote> <rev>` would download, and their
    /// bytes; `None` when git-lfs can't say (no `--json` before git-lfs 3.5).
    fn lfs_to_fetch(
        &self,
        git: &GitCli,
        remote: &str,
        rev: &str,
        quiet: bool,
        cancel: &Cancel,
    ) -> Result<Option<(u64, u64)>, Error> {
        #[derive(serde::Deserialize)]
        struct DryRun {
            transfers: Vec<Transfer>,
        }
        #[derive(serde::Deserialize)]
        struct Transfer {
            size: u64,
        }
        let remote = crate::branches::reject_option_like(remote, "remote")?;
        let rev = crate::branches::reject_option_like(rev, "revision")?;
        let args = ["lfs", "fetch", "--dry-run", "--json", remote, rev];
        let mut cmd = git.command(self.root(), &args);
        if quiet {
            crate::cli::non_interactive(&mut cmd, self.root());
        }
        let out = match run_meter(cmd, Meter::Stderr, &args, &mut |_| {}, &mut || {}, cancel) {
            Ok(out) => out,
            Err(Error::Cancelled) => return Err(Error::Cancelled),
            // The real fetch reports anything that isn't an old git-lfs.
            Err(_) => return Ok(None),
        };
        let plan: DryRun = serde_json::from_str(&out).map_err(|e| {
            Error::Read(format!(
                "git lfs fetch --dry-run --json gave unreadable output: {e}"
            ))
        })?;
        let bytes = plan.transfers.iter().map(|t| t.size).sum();
        Ok(Some((plan.transfers.len() as u64, bytes)))
    }

    /// Whether `info/attributes` or any `.gitattributes` in `rev`'s tree sends any path through LFS.
    pub(crate) fn uses_lfs_at(&self, rev: &str) -> Result<bool, Error> {
        let repo = self.gix();
        if let Ok(info_attrs) = std::fs::read(repo.common_dir().join("info/attributes"))
            && has_lfs_filter(&info_attrs)
        {
            return Ok(true);
        }
        let commit = repo
            .rev_parse_single(rev)
            .map_err(read_err)?
            .object()
            .map_err(read_err)?
            .peel_to_commit()
            .map_err(read_err)?;
        let root_tree = commit.tree().map_err(read_err)?;
        if let Some(root_attrs) = root_tree.find_entry(".gitattributes")
            && root_attrs.mode().is_blob()
        {
            let blob = repo.find_blob(root_attrs.object_id()).map_err(read_err)?;
            if has_lfs_filter(&blob.data) {
                return Ok(true);
            }
        }
        let mut stack = vec![root_tree.id];
        while let Some(tree_id) = stack.pop() {
            let tree = repo.find_tree(tree_id).map_err(read_err)?;
            for entry in tree.iter() {
                let entry = entry.map_err(read_err)?;
                let mode = entry.mode();
                if mode.is_tree() {
                    stack.push(entry.object_id());
                } else if mode.is_blob() && entry.filename() == ".gitattributes" {
                    let blob = repo.find_blob(entry.object_id()).map_err(read_err)?;
                    if has_lfs_filter(&blob.data) {
                        return Ok(true);
                    }
                }
            }
        }
        Ok(false)
    }

    /// Deletes `tmp_pack_*` files a killed fetch left, if they are from this run.
    pub(crate) fn remove_partial_packs(&self, since: SystemTime) {
        let packs = self.gix().objects.store_ref().path().join("pack");
        let Ok(dir) = std::fs::read_dir(&packs) else {
            return;
        };
        for entry in dir.flatten() {
            let name = entry.file_name();
            let fresh = entry
                .metadata()
                .and_then(|m| m.modified())
                .is_ok_and(|t| t >= since);
            if name.to_string_lossy().starts_with("tmp_pack_") && fresh {
                remove_partial_pack_file(&entry.path());
            }
        }
    }
}

fn has_lfs_filter(bytes: &[u8]) -> bool {
    String::from_utf8_lossy(bytes).lines().any(|line| {
        let line = line.trim();
        !line.starts_with('#') && line.split_whitespace().skip(1).any(|t| t == "filter=lfs")
    })
}

struct LfsFetchSpec<'a> {
    remote: &'a str,
    rev: &'a str,
    quiet: bool,
    planned: Option<(u64, u64)>,
}

fn remove_partial_pack_file(path: &Path) {
    for attempt in 0..5 {
        match std::fs::remove_file(path) {
            Ok(()) => return,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(_) if attempt < 4 => {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            Err(_) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_local_and_remote_progress() {
        assert_eq!(
            parse_progress("Receiving objects:  16% (579112/3619449), 295.00 MiB | 30.80 MiB/s"),
            Some(Progress {
                phase: "Receiving objects".into(),
                percent: 16,
                done: 579_112,
                total: 3_619_449,
                bytes: None,
                cancellable: true,
            })
        );
        assert_eq!(
            parse_progress("remote: Counting objects: 100% (20/20), done."),
            Some(Progress {
                phase: "Counting objects".into(),
                percent: 100,
                done: 20,
                total: 20,
                bytes: None,
                cancellable: true,
            })
        );
    }

    #[test]
    fn cancel_child_propagates_parent_without_reversing() {
        let parent = Cancel::default();
        let child = parent.child();
        assert!(!parent.is_cancelled());
        assert!(!child.is_cancelled());
        child.cancel();
        assert!(child.is_cancelled());
        assert!(!parent.is_cancelled());

        let child2 = parent.child();
        parent.cancel();
        assert!(child2.is_cancelled());

        let step = Progress::uncancellable_step("Saving undo snapshot");
        assert!(!step.cancellable);
        assert!(Progress::step("Fetching").cancellable);
    }

    fn lfs_line(file: &str, bytes_done: u64) -> crate::clone::LfsProgress {
        crate::clone::LfsProgress {
            state: "download".into(),
            files_done: 1,
            files_total: 2,
            bytes_done,
            bytes_total: 1_000,
            current_file: file.into(),
        }
    }

    #[test]
    fn rate_needs_a_second_then_averages_the_last_five() {
        let t0 = Instant::now();
        let mut rate = Rate::default();
        assert_eq!(rate.sample(t0, 0), None);
        assert_eq!(rate.sample(t0 + Duration::from_millis(500), 50), None);
        assert_eq!(rate.sample(t0 + Duration::from_secs(2), 200), Some(100));
        // At 8 s the samples before 3 s have dropped out: (1600 - 600) / 2 s.
        rate.sample(t0 + Duration::from_secs(6), 600);
        assert_eq!(rate.sample(t0 + Duration::from_secs(8), 1_600), Some(500));
    }

    #[test]
    fn eta_is_what_is_left_at_the_current_speed() {
        let t0 = Instant::now();
        let mut rate = Rate::default();
        let first = rate.progress(t0, 0, 1_000);
        assert_eq!((first.per_sec, first.eta_secs), (0, None));
        let later = rate.progress(t0 + Duration::from_secs(2), 200, 1_000);
        assert_eq!(later.per_sec, 100);
        assert_eq!(later.eta_secs, Some(8));
        let unknown = Rate::default().progress(t0, 5, 0);
        assert_eq!(unknown.eta_secs, None);
    }

    #[test]
    fn lfs_download_sums_bytes_across_files() {
        let t0 = Instant::now();
        let mut d = LfsDownload::new(2, 2_000);
        d.file(&lfs_line("a.png", 400));
        d.file(&lfs_line("b.png", 100));
        d.file(&lfs_line("a.png", 1_000));
        // A late, smaller line for a file never moves it back.
        d.file(&lfs_line("a.png", 900));
        d.meter(1, 2);
        let p = d.progress(t0);
        assert_eq!(p.phase, "Downloading LFS files");
        assert_eq!((p.done, p.total, p.percent), (1, 2, 55));
        assert_eq!(p.bytes.unwrap().done, 1_100);
    }

    #[test]
    fn lfs_download_without_a_byte_total_counts_files() {
        let mut d = LfsDownload::new(0, 0);
        d.meter(3, 4);
        let p = d.progress(Instant::now());
        assert_eq!((p.done, p.total, p.percent), (3, 4, 75));
        assert_eq!(p.bytes.unwrap().total, 0);
    }

    #[test]
    fn lfs_download_finishes_full_and_reports_bytes_at_most_four_times_a_second() {
        let t0 = Instant::now();
        let mut d = LfsDownload::new(2, 2_000);
        assert!(d.due(t0));
        d.progress(t0);
        assert!(!d.due(t0 + Duration::from_millis(100)));
        assert!(d.due(t0 + Duration::from_millis(250)));
        let done = d.finished(t0 + Duration::from_secs(1));
        assert_eq!((done.done, done.total, done.percent), (2, 2, 100));
        let bytes = done.bytes.unwrap();
        assert_eq!((bytes.done, bytes.eta_secs), (2_000, Some(0)));
    }

    #[test]
    fn ignores_lines_that_are_not_progress() {
        for line in [
            "",
            "Fetching origin",
            "From https://example.invalid/repo",
            " * [new branch]      main       -> origin/main",
            "fatal: unable to access: 50% sure (nope)",
            "Receiving objects: 150% (1/2)",
            "remote: Enumerating objects: 5, done.",
        ] {
            assert_eq!(parse_progress(line), None, "{line:?}");
        }
    }

    #[test]
    fn tail_step_after_maps_done_counters_only() {
        let writing = "Writing objects: 100% (12/12), 1.50 KiB | 1.50 MiB/s, done.";
        assert_eq!(
            tail_step_after(writing, &parse_progress(writing).unwrap()),
            Some(Progress::step("Waiting for remote"))
        );
        let deltas = "remote: Resolving deltas: 100% (8/8), done.";
        assert_eq!(
            tail_step_after(deltas, &parse_progress(deltas).unwrap()),
            Some(Progress::step("Updating refs"))
        );
        let updating = "Updating files: 100% (5/5), done.";
        assert_eq!(
            tail_step_after(updating, &parse_progress(updating).unwrap()),
            Some(Progress::uncancellable_step("Finishing checkout"))
        );
        let in_progress = "Writing objects: 50% (6/12), done.";
        assert_eq!(
            tail_step_after(in_progress, &parse_progress(in_progress).unwrap()),
            None
        );
        let not_done = "Writing objects: 100% (12/12), 1.50 KiB | 1.50 MiB/s";
        assert_eq!(
            tail_step_after(not_done, &parse_progress(not_done).unwrap()),
            None
        );
    }

    #[test]
    fn lfs_upload_sums_bytes_across_uploaded_files() {
        let t0 = Instant::now();
        let mut up = LfsUpload::default();
        assert!(!up.file(&lfs_line("ignored.bin", 100)));
        assert!(up.file(&crate::clone::LfsProgress {
            state: "upload".into(),
            files_done: 1,
            files_total: 2,
            bytes_done: 300,
            bytes_total: 1_000,
            current_file: "a.bin".into(),
        }));
        let mid = up.progress(t0);
        assert_eq!(mid.phase, "Uploading LFS files");
        assert_eq!((mid.done, mid.total, mid.percent), (1, 2, 50));
        assert_eq!(mid.bytes.as_ref().unwrap().total, 0);

        assert!(up.file(&crate::clone::LfsProgress {
            state: "upload".into(),
            files_done: 1,
            files_total: 2,
            bytes_done: 700,
            bytes_total: 1_000,
            current_file: "b.bin".into(),
        }));
        let with_total = up.progress(t0 + Duration::from_millis(300));
        assert_eq!(with_total.percent, 50);
        assert_eq!(with_total.bytes.as_ref().unwrap().done, 1_000);
        assert_eq!(with_total.bytes.as_ref().unwrap().total, 2_000);
    }

    #[test]
    fn missing_lfs_between_counts_only_changed_unhydrated_pointers() {
        let t = crate::testing::TestRepo::init();
        let p1 = "version https://git-lfs.github.com/spec/v1\noid sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef\nsize 1200\n";
        let p2 = "version https://git-lfs.github.com/spec/v1\noid sha256:fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210\nsize 800\n";
        t.write("base.bin", p1).commit_all("base");
        t.git(&["branch", "upstream"]);
        t.git(&["checkout", "-q", "upstream"]);
        t.write("added.bin", p2)
            .write("copy.bin", p2)
            .write("plain.txt", "hello")
            .commit_all("upstream change");
        t.git(&["checkout", "-q", "main"]);

        let repo = crate::repo::open(t.path()).unwrap();
        assert_eq!(
            repo.missing_lfs_between(Some("HEAD"), "main").unwrap(),
            (0, 0)
        );
        // Same OID in two files is deduplicated to 1 object, 800 bytes.
        assert_eq!(
            repo.missing_lfs_between(Some("HEAD"), "upstream").unwrap(),
            (1, 800)
        );

        let hydrated_path = crate::lfs::lfs_object_path(
            &repo,
            "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210",
        );
        std::fs::create_dir_all(hydrated_path.parent().unwrap()).unwrap();
        std::fs::write(&hydrated_path, b"data").unwrap();
        assert_eq!(
            repo.missing_lfs_between(Some("HEAD"), "upstream").unwrap(),
            (0, 0)
        );
    }

    #[test]
    fn run_meter_returns_promptly_when_child_exits_with_detached_pipe_holder() {
        // Windows children inherit every inheritable handle, so the holder would also
        // keep this process's stdout / stderr (the test runner's pipes) open after the
        // test ends. Children asking for our stdio get their own duplicate anyway.
        #[cfg(windows)]
        for handle in [
            std::os::windows::io::AsRawHandle::as_raw_handle(&std::io::stdout()),
            std::os::windows::io::AsRawHandle::as_raw_handle(&std::io::stderr()),
        ] {
            use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};
            // SAFETY: the process's own std handles, valid while it runs.
            unsafe { SetHandleInformation(handle.cast(), HANDLE_FLAG_INHERIT, 0) };
        }
        let mut cmd = if cfg!(windows) {
            let mut c = std::process::Command::new("cmd");
            c.args(["/C", "start /B ping -n 6 127.0.0.1"]);
            c
        } else {
            let mut c = std::process::Command::new("sh");
            c.args(["-c", "sleep 5 &"]);
            c
        };
        crate::cli::no_console_window(&mut cmd);
        cmd.stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());

        let started = Instant::now();
        run_meter(
            cmd,
            Meter::Stderr,
            &["test"],
            &mut |_| {},
            &mut || {},
            &Cancel::default(),
        )
        .unwrap();
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "hung waiting on detached grandchild pipe handle: {:?}",
            started.elapsed()
        );
    }
}
