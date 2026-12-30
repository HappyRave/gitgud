use std::io;
use std::process::{Child, Command};

/// A child process and every process it starts, ended together by [`ProcessTree::kill`].
///
/// On Windows the child starts suspended, joins a Job Object, then resumes, so
/// nothing it spawns can escape the job (spike 4.5: `taskkill /T` misses
/// grandchildren whose parent already exited, e.g. a shell's background job).
pub struct ProcessTree {
    pub child: Child,
    #[cfg(windows)]
    job: windows_sys::Win32::Foundation::HANDLE,
}

// The job handle is only used through this owner.
#[cfg(windows)]
unsafe impl Send for ProcessTree {}

#[cfg(windows)]
impl ProcessTree {
    pub fn spawn(cmd: &mut Command) -> io::Result<Self> {
        use std::os::windows::io::AsRawHandle;
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
        use windows_sys::Win32::System::JobObjects::{AssignProcessToJobObject, CreateJobObjectW};
        use windows_sys::Win32::System::Threading::{CREATE_NO_WINDOW, CREATE_SUSPENDED};

        cmd.creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED);
        let _until_resumed = starting()?;
        let mut child = cmd.spawn()?;
        let fail = |child: &mut Child, job: HANDLE| {
            let err = io::Error::last_os_error();
            let _ = child.kill();
            if !job.is_null() {
                // SAFETY: `job` came from CreateJobObjectW and is closed once.
                unsafe { CloseHandle(job) };
            }
            err
        };
        // SAFETY: plain Win32 calls; null attributes and name are allowed.
        let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if job.is_null() {
            return Err(fail(&mut child, job));
        }
        // SAFETY: both handles are valid; the process is suspended, so it has
        // started nothing yet.
        if unsafe { AssignProcessToJobObject(job, child.as_raw_handle() as HANDLE) } == 0 {
            return Err(fail(&mut child, job));
        }
        if let Err(e) = resume(child.as_raw_handle() as HANDLE) {
            let _ = fail(&mut child, job);
            return Err(e);
        }
        Ok(Self { child, job })
    }

    /// Ends the child and every process in its job.
    pub fn kill(&mut self) {
        use windows_sys::Win32::System::JobObjects::TerminateJobObject;
        // SAFETY: `self.job` is a live job handle owned by `self`.
        if unsafe { TerminateJobObject(self.job, 1) } == 0 {
            let _ = self.child.kill();
        }
    }
}

#[cfg(windows)]
impl Drop for ProcessTree {
    fn drop(&mut self) {
        // SAFETY: closed exactly once, here. Without KILL_ON_JOB_CLOSE this leaves
        // background work git started (an auto gc) running.
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.job) };
    }
}

/// Locked while a process is suspended, since one nobody resumes stays forever; true once
/// gitgud exits.
#[cfg(windows)]
static EXITING: std::sync::Mutex<bool> = std::sync::Mutex::new(false);

/// Waits for the process being started, then refuses new ones. For just before
/// [`std::process::exit`]; a `main` that returns does it by itself.
pub extern "C" fn stop_starting() {
    #[cfg(windows)]
    {
        *crate::sync::lock(&EXITING) = true;
    }
}

#[cfg(windows)]
fn starting() -> io::Result<std::sync::MutexGuard<'static, bool>> {
    static AT_EXIT: std::sync::Once = std::sync::Once::new();
    unsafe extern "C" {
        fn atexit(run: extern "C" fn()) -> i32;
    }
    AT_EXIT.call_once(|| {
        // SAFETY: `stop_starting` lives as long as the program and doesn't unwind.
        if unsafe { atexit(stop_starting) } != 0 {
            eprintln!("gitgud: a process started while gitgud exits may stay suspended");
        }
    });
    let exiting = crate::sync::lock(&EXITING);
    if *exiting {
        return Err(io::Error::other("gitgud is closing"));
    }
    Ok(exiting)
}

/// Resumes a process started with `CREATE_SUSPENDED` in O(1) without enumerating system threads.
#[cfg(windows)]
fn resume(process_handle: windows_sys::Win32::Foundation::HANDLE) -> io::Result<()> {
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtResumeProcess(process_handle: windows_sys::Win32::Foundation::HANDLE) -> i32;
    }
    // SAFETY: `process_handle` is a valid handle owned by `Child`.
    let status = unsafe { NtResumeProcess(process_handle) };
    if status != 0 {
        return Err(io::Error::other(format!(
            "NtResumeProcess failed: 0x{:08x}",
            status as u32
        )));
    }
    Ok(())
}

#[cfg(unix)]
impl ProcessTree {
    pub fn spawn(cmd: &mut Command) -> io::Result<Self> {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
        Ok(Self {
            child: cmd.spawn()?,
        })
    }

    pub fn kill(&mut self) {
        let pid = self.child.id();
        if pid > 1
            && let Ok(pgid) = i32::try_from(pid)
        {
            unsafe extern "C" {
                fn kill(pid: i32, sig: i32) -> i32;
            }
            // SAFETY: pgid is the process group created via process_group(0) above.
            unsafe {
                kill(-pgid, 9);
            }
        }
        let _ = self.child.kill();
    }
}

#[cfg(all(not(windows), not(unix)))]
impl ProcessTree {
    pub fn spawn(cmd: &mut Command) -> io::Result<Self> {
        Ok(Self {
            child: cmd.spawn()?,
        })
    }

    pub fn kill(&mut self) {
        let _ = self.child.kill();
    }
}

#[cfg(all(test, windows))]
mod tests {
    use std::io::Read;
    use std::process::Stdio;
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;

    const EXITS: &str = "GITGUD_TEST_EXITS_WHILE_STARTING";

    #[test]
    fn exiting_while_processes_start_leaves_none_suspended() {
        if let Some(how) = std::env::var_os(EXITS) {
            for _ in 0..4 {
                std::thread::spawn(|| {
                    while let Ok(mut tree) =
                        ProcessTree::spawn(Command::new("cmd").args(["/c", "exit"]))
                    {
                        let _ = tree.child.wait();
                    }
                });
            }
            std::thread::sleep(Duration::from_millis(60));
            if how == "main returns" {
                return;
            }
            stop_starting();
            std::process::exit(0);
        }
        for how in ["main returns", "process::exit"].repeat(8) {
            let mut cmd = Command::new(std::env::current_exe().unwrap());
            cmd.args([
                "--exact",
                "--nocapture",
                "job::tests::exiting_while_processes_start_leaves_none_suspended",
            ])
            .env(EXITS, how)
            .stdout(Stdio::piped());
            let mut exiting = ProcessTree::spawn(&mut cmd).unwrap();
            let mut out = exiting.child.stdout.take().unwrap();
            let (tx, rx) = mpsc::channel();
            std::thread::spawn(move || {
                let _ = out.read_to_end(&mut Vec::new());
                let _ = tx.send(());
            });
            // A process left suspended keeps the pipe it inherited open.
            let ended = rx.recv_timeout(Duration::from_secs(10));
            exiting.kill();
            assert!(ended.is_ok(), "{how}: a process never ended");
            assert_eq!(exiting.child.wait().unwrap().code(), Some(0));
        }
    }
}
