use std::collections::HashMap;
use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Command, Output, Stdio};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};
use std::time::SystemTime;

use crate::git::{GitInfo, GitSource, GitVersion};
use crate::repo::Error;
use crate::sync::lock;

/// Runs the `git` CLI for writes, so hooks, credential helpers and user config
/// behave as in a terminal.
#[derive(Debug, Clone)]
pub struct GitCli {
    path: PathBuf,
    version: GitVersion,
    source: GitSource,
    extra_path: Option<PathBuf>,
    lfs_version: Arc<OnceLock<Option<String>>>,
}

impl GitCli {
    pub fn new(info: &GitInfo) -> Self {
        let extra_path = (info.source != GitSource::System)
            .then(|| info.path.parent().map(Path::to_path_buf))
            .flatten();
        Self {
            path: info.path.clone(),
            version: info.version,
            source: info.source,
            extra_path,
            lfs_version: Arc::new(OnceLock::new()),
        }
    }

    /// The git this runs, as it was found.
    #[must_use]
    pub fn info(&self) -> GitInfo {
        GitInfo {
            path: self.path.clone(),
            version: self.version,
            source: self.source,
        }
    }

    /// Cached `git lfs version` output (runs in the temp folder once per CLI instance
    /// so bloated per-repo `.git/config` files cannot slow it down).
    #[must_use]
    pub fn lfs_version(&self) -> Option<&str> {
        self.lfs_version
            .get_or_init(|| {
                let temp = std::env::temp_dir();
                let (code, out, _) = self.run_status(&temp, &["lfs", "version"], None).ok()?;
                if code != 0 {
                    return None;
                }
                let trimmed = out.trim();
                (!trimmed.is_empty()).then(|| trimmed.to_owned())
            })
            .as_deref()
    }

    /// The git executable this runs.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    #[must_use]
    pub fn version(&self) -> GitVersion {
        self.version
    }

    /// Runs `git <args>` in `cwd`, feeding `stdin`, and returns stdout.
    ///
    /// # Errors
    /// [`Error::Command`] when git can't start or exits non-zero; the message is
    /// git's stderr, or stdout when stderr is empty (`git commit` reports
    /// "nothing to commit" there).
    pub fn run(&self, cwd: &Path, args: &[&str], stdin: Option<&[u8]>) -> Result<String, Error> {
        self.run_env(cwd, args, stdin, &[])
    }

    /// As [`GitCli::run`], with extra environment variables (`GIT_INDEX_FILE`...).
    ///
    /// # Errors
    /// As [`GitCli::run`].
    pub fn run_env(
        &self,
        cwd: &Path,
        args: &[&str],
        stdin: Option<&[u8]>,
        env: &[(&str, &Path)],
    ) -> Result<String, Error> {
        self.run_bytes_env(cwd, args, stdin, env)
            .map(|out| String::from_utf8_lossy(&out).into_owned())
    }

    /// As [`GitCli::run`], returning stdout's exact bytes: for patches and file
    /// contents, which may not be UTF-8.
    ///
    /// # Errors
    /// As [`GitCli::run`].
    pub fn run_bytes(
        &self,
        cwd: &Path,
        args: &[&str],
        stdin: Option<&[u8]>,
    ) -> Result<Vec<u8>, Error> {
        self.run_bytes_env(cwd, args, stdin, &[])
    }

    fn run_bytes_env(
        &self,
        cwd: &Path,
        args: &[&str],
        stdin: Option<&[u8]>,
        env: &[(&str, &Path)],
    ) -> Result<Vec<u8>, Error> {
        let env_os: Vec<(&str, &std::ffi::OsStr)> =
            env.iter().map(|(k, v)| (*k, v.as_os_str())).collect();
        stdout_of(
            args,
            self.run_piped_stdin(cwd, args, stdin, &env_os, false)?,
        )
    }

    fn run_piped_stdin(
        &self,
        cwd: &Path,
        args: &[&str],
        stdin: Option<&[u8]>,
        env: &[(&str, &std::ffi::OsStr)],
        discard_stdout: bool,
    ) -> Result<Output, Error> {
        let mut cmd = self.command(cwd, args);
        cmd.envs(env.iter().copied());
        if discard_stdout {
            cmd.stdout(Stdio::null());
        }
        // A git that exits without reading all of stdin isn't an error.
        let writer = stdin.map(|bytes| -> StdinWriter<'_> {
            Box::new(move |pipe| {
                let _ = pipe.write_all(bytes);
                Ok(())
            })
        });
        run_to_end(cmd, args, writer)
    }

    /// Runs `git <args>` in `cwd` while streaming stdin from `writer` on a concurrent thread.
    pub(crate) fn run_stream_stdin(
        &self,
        cwd: &Path,
        args: &[&str],
        writer: impl FnOnce(&mut ChildStdin) -> Result<(), Error> + Send,
    ) -> Result<String, Error> {
        let output = run_to_end(self.command(cwd, args), args, Some(Box::new(writer)))?;
        stdout_of(args, output).map(|out| String::from_utf8_lossy(&out).into_owned())
    }

    /// Runs `git <args>` with stdout discarded (suitable for large streaming filters like `git lfs smudge`),
    /// feeding optional `stdin` and extra environment variables (`GIT_LFS_SKIP_SMUDGE`...).
    ///
    /// # Errors
    /// [`Error::Command`] when git cannot start or exits non-zero.
    pub fn run_discard_stdout_env(
        &self,
        cwd: &Path,
        args: &[&str],
        stdin: Option<&[u8]>,
        env: &[(&str, &std::ffi::OsStr)],
    ) -> Result<(), Error> {
        stdout_of(args, self.run_piped_stdin(cwd, args, stdin, env, true)?).map(drop)
    }

    /// Runs `git <args>` and returns its exit code with stdout and stderr, for
    /// commands whose non-zero exit is an answer, not a failure (`merge-file`
    /// counts conflicts, `merge-tree` exits 1 when there are some).
    ///
    /// # Errors
    /// [`Error::Command`] only when git can't start or is killed by a signal.
    pub fn run_status(
        &self,
        cwd: &Path,
        args: &[&str],
        stdin: Option<&[u8]>,
    ) -> Result<(i32, String, String), Error> {
        let (code, stdout, stderr) = self.run_status_bytes(cwd, args, stdin)?;
        Ok((code, String::from_utf8_lossy(&stdout).into_owned(), stderr))
    }

    /// As [`GitCli::run_status`], with stdout's exact bytes.
    ///
    /// # Errors
    /// As [`GitCli::run_status`].
    pub fn run_status_bytes(
        &self,
        cwd: &Path,
        args: &[&str],
        stdin: Option<&[u8]>,
    ) -> Result<(i32, Vec<u8>, String), Error> {
        let output = self.run_piped_stdin(cwd, args, stdin, &[], false)?;
        let code = output
            .status
            .code()
            .ok_or_else(|| command_error(args, "git was killed".into()))?;
        Ok((
            code,
            output.stdout,
            String::from_utf8_lossy(&output.stderr).into_owned(),
        ))
    }

    /// Runs `git <args>` quietly without any interactive prompts (for background fetch/refresh).
    ///
    /// # Errors
    /// As [`GitCli::run`].
    pub fn run_background(&self, cwd: &Path, args: &[&str]) -> Result<String, Error> {
        let mut cmd = self.command(cwd, args);
        non_interactive(&mut cmd, cwd);
        stdout_of(args, run_to_end(cmd, args, None)?)
            .map(|out| String::from_utf8_lossy(&out).into_owned())
    }

    /// `git <args>` in `cwd` with piped output, no console window and no prompts.
    pub(crate) fn command(&self, cwd: &Path, args: &[&str]) -> Command {
        crate::jobs::log_command(args);
        let mut cmd = Command::new(&self.path);
        cmd.args(args)
            .current_dir(cwd)
            .env("GIT_TERMINAL_PROMPT", "0")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(dir) = &self.extra_path {
            let current = std::env::var_os("PATH").unwrap_or_default();
            let paths = std::iter::once(dir.clone()).chain(std::env::split_paths(&current));
            if let Ok(joined) = std::env::join_paths(paths) {
                cmd.env("PATH", joined);
            }
        }
        no_console_window(&mut cmd);
        cmd
    }
}

type StdinWriter<'a> = Box<dyn FnOnce(&mut ChildStdin) -> Result<(), Error> + Send + 'a>;

/// Runs `cmd` to its end, `writer` filling its stdin. That happens on another thread, so a
/// git that writes before it has read all of stdin can't deadlock against us.
fn run_to_end(
    mut cmd: Command,
    args: &[&str],
    writer: Option<StdinWriter<'_>>,
) -> Result<Output, Error> {
    let fail = |e: std::io::Error| command_error(args, e.to_string());
    if writer.is_some() {
        cmd.stdin(Stdio::piped());
    }
    let mut child = cmd.spawn().map_err(fail)?;
    let pipe = child.stdin.take();
    let (written, output) = std::thread::scope(|s| {
        let writing = writer
            .zip(pipe)
            .map(|(write, mut pipe)| s.spawn(move || write(&mut pipe)));
        let output = child.wait_with_output();
        let written = writing.map_or(Ok(()), |w| {
            w.join()
                .unwrap_or_else(|_| Err(command_error(args, "stdin writer panicked".into())))
        });
        (written, output)
    });
    written?;
    let output = output.map_err(fail)?;
    log_output(&output.status, &output.stderr);
    Ok(output)
}

/// A finished git's stdout, or its message when it failed.
fn stdout_of(args: &[&str], output: Output) -> Result<Vec<u8>, Error> {
    if output.status.success() {
        return Ok(output.stdout);
    }
    Err(command_error(
        args,
        failure_message(
            &String::from_utf8_lossy(&output.stdout),
            &String::from_utf8_lossy(&output.stderr),
        ),
    ))
}

/// Hands a finished git's stderr (hook output, warnings) and a failing exit code
/// to the thread's job log.
pub(crate) fn log_output(status: &std::process::ExitStatus, stderr: &[u8]) {
    use crate::jobs::{LogKind, log, log_lines};
    log_lines(
        LogKind::Out,
        &redact_credentials(&String::from_utf8_lossy(stderr)),
    );
    if !status.success() {
        log(LogKind::Out, || match status.code() {
            Some(code) => format!("exit {code}"),
            None => "git was killed".to_owned(),
        });
    }
}

/// No credential prompt or SSH question: a background run must fail, not wait.
pub(crate) fn non_interactive(cmd: &mut Command, cwd: &Path) {
    cmd.env("GCM_INTERACTIVE", "never")
        .env("GIT_ASKPASS", "")
        .env("SSH_ASKPASS", "");
    if std::env::var_os("GIT_SSH_COMMAND").is_none() && !has_configured_ssh_command(cwd) {
        cmd.env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes");
    }
}

type FileStamp = (Option<SystemTime>, u64);

#[derive(Clone, PartialEq, Eq, Hash)]
struct SshCacheKey {
    cwd: PathBuf,
    global_env: Option<OsString>,
    system_env: Option<OsString>,
    home_env: Option<OsString>,
}

struct SshCacheEntry {
    repo_config: PathBuf,
    repo_stamp: Option<FileStamp>,
    global_config: Option<PathBuf>,
    global_stamp: Option<FileStamp>,
    has_ssh_command: bool,
}

static SSH_CMD_CACHE: LazyLock<Mutex<HashMap<SshCacheKey, SshCacheEntry>>> =
    LazyLock::new(Mutex::default);

fn file_stamp(path: &Path) -> Option<FileStamp> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok(), meta.len()))
}

fn global_config_path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("GIT_CONFIG_GLOBAL").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(p));
    }
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)?;
    Some(home.join(".gitconfig"))
}

fn has_configured_ssh_command(cwd: &Path) -> bool {
    let key = SshCacheKey {
        cwd: cwd.to_path_buf(),
        global_env: std::env::var_os("GIT_CONFIG_GLOBAL"),
        system_env: std::env::var_os("GIT_CONFIG_SYSTEM"),
        home_env: std::env::var_os("HOME"),
    };
    {
        let cache = lock(&SSH_CMD_CACHE);
        if let Some(entry) = cache.get(&key)
            && file_stamp(&entry.repo_config) == entry.repo_stamp
            && entry.global_config.as_deref().and_then(file_stamp) == entry.global_stamp
        {
            return entry.has_ssh_command;
        }
    }

    if let Ok(repo) = gix::discover(cwd) {
        let has_ssh_command = repo
            .config_snapshot()
            .string("core.sshCommand")
            .is_some_and(|s| !s.iter().all(u8::is_ascii_whitespace));
        let repo_config = repo.common_dir().join("config");
        let repo_stamp = file_stamp(&repo_config);
        let global_config = global_config_path();
        let global_stamp = global_config.as_deref().and_then(file_stamp);
        let mut cache = lock(&SSH_CMD_CACHE);
        if cache.len() >= 64 {
            cache.clear();
        }
        cache.insert(
            key,
            SshCacheEntry {
                repo_config,
                repo_stamp,
                global_config,
                global_stamp,
                has_ssh_command,
            },
        );
        return has_ssh_command;
    }
    gix::config::File::from_globals()
        .ok()
        .and_then(|cfg| {
            cfg.string("core.sshCommand")
                .map(|s| !s.iter().all(u8::is_ascii_whitespace))
        })
        .unwrap_or(false)
}

pub(crate) fn command_error(args: &[&str], message: String) -> Error {
    Error::Command {
        command: redact_credentials(&format!("git {}", args.join(" "))),
        message: redact_credentials(&message),
    }
}

pub(crate) fn redact_credentials(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(sep) = rest.find("://") {
        let scheme = &rest[..sep];
        let scheme_len = scheme
            .bytes()
            .rev()
            .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
            .count();
        let after_sep = &rest[sep + 3..];
        let auth_end = after_sep
            .find(|c: char| matches!(c, '/' | '?' | '#' | '\'' | '"') || c.is_whitespace())
            .unwrap_or(after_sep.len());
        let authority = &after_sep[..auth_end];
        if scheme_len > 0
            && let Some(at) = authority.rfind('@')
        {
            out.push_str(&rest[..sep + 3]);
            out.push_str("***");
            out.push_str(&authority[at..]);
            rest = &after_sep[auth_end..];
            continue;
        }
        out.push_str(&rest[..sep + 3]);
        rest = after_sep;
    }
    out.push_str(rest);
    out
}

/// git's stderr, or its stdout when stderr is empty.
pub(crate) fn failure_message(stdout: &str, stderr: &str) -> String {
    if stderr.trim().is_empty() {
        stdout.trim().to_owned()
    } else {
        stderr.trim().to_owned()
    }
}

#[cfg(windows)]
pub(crate) fn no_console_window(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
pub(crate) fn no_console_window(_: &mut Command) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_which_git_it_runs() {
        let info = crate::git::locate().unwrap();
        assert_eq!(GitCli::new(&info).info(), info);
    }

    #[test]
    fn redacts_embedded_url_credentials_in_command_errors() {
        assert_eq!(
            redact_credentials("fatal: https://alice:s3cr3t@github.com/org/repo.git failed"),
            "fatal: https://***@github.com/org/repo.git failed"
        );
        assert_eq!(
            redact_credentials("https://ghp_token@github.com/org/repo.git"),
            "https://***@github.com/org/repo.git"
        );
        assert_eq!(
            redact_credentials("https://user:p@ss@word@example.com/repo.git"),
            "https://***@example.com/repo.git"
        );
        assert_eq!(
            redact_credentials("git@github.com:org/repo.git and dev@example.com"),
            "git@github.com:org/repo.git and dev@example.com"
        );
        assert_eq!(redact_credentials("plain git error"), "plain git error");

        let err = command_error(
            &["fetch", "https://user:secret@example.com/r.git"],
            "remote: https://tok@example.com/r.git rejected".into(),
        );
        let Error::Command { command, message } = err else {
            panic!("expected Error::Command");
        };
        assert_eq!(command, "git fetch https://***@example.com/r.git");
        assert_eq!(message, "remote: https://***@example.com/r.git rejected");
    }
}
