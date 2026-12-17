use std::io;
use std::process::{Child, Command};

/// A child process and every process it starts, ended together by [`ProcessTree::kill`].
///
/// On Windows the child starts suspended, joins a Job Object, then resumes, so
/// nothing it spawns can escape the job (spike 4.5: `taskkill /T` misses
/// grandchildren whose parent already exited, e.g. a shell's background job).
pub(crate) struct ProcessTree {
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
