use std::cell::RefCell;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::cli::{GitCli, command_error, failure_message, redact_credentials};
use crate::job::ProcessTree;
use crate::jobs::LogKind;
pub use crate::progress::{ByteProgress, Cancel, Progress};
use crate::progress::{LfsTail, TempProgressFile};
use crate::repo::{Error, read_err};
use crate::traffic::{Moved, TransferMeter, count_command};
use crate::transfer::{LfsDownload, LfsUpload};

/// How often a running task checks whether it was cancelled.
const POLL: Duration = Duration::from_millis(25);

/// Parses git's `--progress` lines, with or without the `remote: ` prefix.
fn parse_progress(line: &str) -> Option<Progress> {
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
fn tail_step_after(raw_line: &str, parsed: &Progress) -> Option<Progress> {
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
        let file = TempProgressFile::create()?;
        let mut cmd = self.command(cwd, args);
        cmd.env("GIT_LFS_PROGRESS", &file.path);
        let mut tail = LfsTail::open(&file.path);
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
            for more in lines.iter().filter_map(|line| u.file(line)) {
                saw_upload = true;
                count_command(Some(cwd), Moved::up(more));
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

    /// Runs `git <args>`, a smudge of LFS `pointer` to an object of `size` bytes, its
    /// output discarded.
    ///
    /// # Errors
    /// [`Error::Cancelled`] after a cancel, [`Error::Command`] when git fails.
    pub(crate) fn run_lfs_smudge_with_progress(
        &self,
        cwd: &Path,
        args: &[&str],
        pointer: &str,
        size: u64,
        on_progress: &mut dyn FnMut(Progress),
        cancel: &Cancel,
    ) -> Result<(), Error> {
        // A pointer fits in the pipe's buffer, so it is written before git starts.
        let (stdin, mut pointer_in) = std::io::pipe().map_err(read_err)?;
        pointer_in.write_all(pointer.as_bytes()).map_err(read_err)?;
        drop(pointer_in);
        let mut cmd = self.command(cwd, args);
        cmd.env("GIT_LFS_SKIP_SMUDGE", "0")
            .stdin(stdin)
            .stdout(std::process::Stdio::null());
        let download = LfsDownload::new(1, size);
        run_lfs_download(cmd, Meter::Stderr, args, download, on_progress, cancel)
    }
}

/// Runs git-lfs command `cmd`, reporting `download` from its meter and the bytes it
/// writes to `GIT_LFS_PROGRESS`.
pub(crate) fn run_lfs_download(
    mut cmd: std::process::Command,
    meter: Meter,
    args: &[&str],
    download: LfsDownload,
    on_progress: &mut dyn FnMut(Progress),
    cancel: &Cancel,
) -> Result<(), Error> {
    let download = RefCell::new(download);
    on_progress(download.borrow_mut().progress(Instant::now()));
    let dir = cmd.get_current_dir().map(Path::to_path_buf);
    let file = TempProgressFile::create()?;
    // git-lfs draws its meter only on a terminal otherwise.
    cmd.env("GIT_LFS_FORCE_PROGRESS", "1")
        .env("GIT_LFS_PROGRESS", &file.path);
    let mut tail = LfsTail::open(&file.path);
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
            count_command(dir.as_deref(), Moved::down(d.file(line)));
        }
        let now = Instant::now();
        if !lines.is_empty() && d.due(now) {
            (report.borrow_mut())(d.progress(now));
        }
    };
    run_meter(cmd, meter, args, &mut on_meter, &mut tick, cancel)?;
    let done = download.borrow_mut().finished(Instant::now());
    (report.borrow_mut())(done);
    Ok(())
}

/// Where a command draws its progress meter: git uses stderr, a forced
/// git-lfs meter stdout.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Meter {
    Stderr,
    Stdout,
}

pub fn run_progress(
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

pub(crate) fn run_meter(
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
    let dir = cmd.get_current_dir().map(Path::to_path_buf);
    let mut transfer = TransferMeter::default();
    let mut tree = ProcessTree::spawn(&mut cmd).map_err(|e| command_error(args, e.to_string()))?;
    let stdout: Box<dyn Read + Send> = match tree.child.stdout.take() {
        Some(pipe) => Box::new(pipe),
        None => Box::new(std::io::empty()),
    };
    let stderr = Box::new(tree.child.stderr.take().expect("stderr is piped"));

    let (tx, rx) = mpsc::channel::<String>();
    let (lines, mut rest): (Box<dyn Read + Send>, Box<dyn Read + Send>) = match meter {
        Meter::Stderr => (stderr, stdout),
        Meter::Stdout => (stdout, stderr),
    };
    let err_reader = std::thread::spawn(move || send_lines(lines, &tx));
    let out_buf = Arc::new(Mutex::new(Vec::<u8>::new()));
    let out_shared = out_buf.clone();
    let out_reader = std::thread::spawn(move || {
        let mut chunk = [0u8; 8192];
        loop {
            match rest.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => crate::sync::lock(&out_shared).extend_from_slice(&chunk[..n]),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
    });

    let mut messages = Vec::new();
    let mut handle_line =
        |line: String, on_progress: &mut dyn FnMut(Progress)| match parse_progress(&line) {
            Some(p) => {
                if let Some(more) = transfer.line(&line) {
                    count_command(dir.as_deref(), more);
                }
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
            if exited.is_none() {
                tree.kill();
                let _ = tree.child.wait();
            }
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
        let _ = out_reader.join();
        tick();
        String::from_utf8_lossy(&std::mem::take(&mut *crate::sync::lock(&out_buf))).into_owned()
    } else {
        while let Ok(line) = rx.try_recv() {
            handle_line(line, on_progress);
        }
        tick();
        if out_reader.is_finished() {
            let _ = out_reader.join();
        }
        // A detached grandchild may still hold the pipe handle: do not block on err_reader.
        let bytes = std::mem::take(&mut *crate::sync::lock(&out_buf));
        String::from_utf8_lossy(&bytes).into_owned()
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
