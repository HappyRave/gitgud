use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::io::Read;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant, SystemTime};

use serde::Serialize;

use crate::cli::{GitCli, command_error, failure_message};
use crate::job::ProcessTree;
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
        *seen = (*seen).max(line.bytes_done);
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
    loop {
        if cancel.is_cancelled() {
            tree.kill();
            let _ = tree.child.wait();
            return Err(Error::Cancelled);
        }
        match rx.recv_timeout(POLL) {
            Ok(line) => match parse_progress(&line) {
                Some(p) => on_progress(p),
                None => messages.push(line),
            },
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        tick();
    }
    let status = tree
        .child
        .wait()
        .map_err(|e| command_error(args, e.to_string()))?;
    let _ = err_reader.join();
    let rest = String::from_utf8_lossy(&out_reader.join().unwrap_or_default()).into_owned();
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
        let mut args = vec!["fetch"];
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
}
