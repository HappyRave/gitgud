use std::collections::HashMap;
use std::time::{Duration, Instant};

use serde::Serialize;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

const TREE_SCAN_EVERY: Duration = Duration::from_secs(10);

/// gitgud's CPU and memory, its whole process tree counted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AppStats {
    /// Share of the whole machine, 0–100 (100 = every core busy).
    pub cpu: f32,
    /// Private working set of gitgud's own process (working set where unavailable).
    pub app_bytes: u64,
    /// Private working set of the WebView2 processes drawing the window (working set where unavailable).
    pub view_bytes: u64,
    /// Private working set of everything else gitgud started: git and its helpers (working set where unavailable).
    pub git_bytes: u64,
}

/// One process as [`summarize`] needs it.
#[derive(Debug, Clone)]
pub struct Proc {
    pub pid: u32,
    pub parent: Option<u32>,
    pub name: String,
    /// Percent of one core, as the OS reports it.
    pub cpu: f32,
    pub bytes: u64,
}

/// Samples [`AppStats`] for a process tree; keep one and call [`ProcessMonitor::sample`]
/// at an interval, since CPU use is measured between two samples.
pub struct ProcessMonitor {
    sys: System,
    root: u32,
    cores: f32,
    tree_pids: Vec<Pid>,
    last_tree_scan: Option<Instant>,
}

impl ProcessMonitor {
    /// Watches the tree under `root` (gitgud's own process in the app).
    ///
    /// # Errors
    /// When the OS can't be queried for processes.
    pub fn new(root: u32) -> Result<Self, String> {
        let sys = System::new().map_err(|e| format!("cannot read processes: {e:?}"))?;
        let cores = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
        #[allow(clippy::cast_precision_loss)]
        let cores = cores as f32;
        Ok(Self {
            sys,
            root,
            cores,
            tree_pids: Vec::new(),
            last_tree_scan: None,
        })
    }

    fn discover_tree(&mut self) {
        self.sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing(),
        );
        let mut children: HashMap<u32, Vec<Pid>> = HashMap::new();
        let all = self.sys.processes();
        for (&pid, p) in all {
            if let Some(parent) = p.parent().map(Pid::as_u32)
                && parent != pid.as_u32()
            {
                children.entry(parent).or_default().push(pid);
            }
        }
        let root_pid = Pid::from_u32(self.root);
        self.tree_pids.clear();
        let mut seen = std::collections::HashSet::new();
        if all.contains_key(&root_pid) {
            let mut stack = vec![root_pid];
            while let Some(pid) = stack.pop() {
                if !seen.insert(pid) {
                    continue;
                }
                self.tree_pids.push(pid);
                if let Some(kids) = children.get(&pid.as_u32()) {
                    stack.extend(kids.iter().copied());
                }
            }
        }
        self.last_tree_scan = Some(Instant::now());
    }

    /// Refreshes gitgud's process tree periodically (every 10 s), and samples CPU/memory only for those PIDs.
    pub fn sample(&mut self) -> AppStats {
        if self.tree_pids.is_empty()
            || self
                .last_tree_scan
                .is_none_or(|t| t.elapsed() >= TREE_SCAN_EVERY)
        {
            self.discover_tree();
        }
        if self.tree_pids.is_empty() {
            return AppStats::default();
        }
        let kind = if cfg!(windows) {
            ProcessRefreshKind::nothing().with_cpu()
        } else {
            ProcessRefreshKind::nothing().with_cpu().with_memory()
        };
        self.sys
            .refresh_processes_specifics(ProcessesToUpdate::Some(&self.tree_pids), true, kind);
        self.tree_pids
            .retain(|pid| self.sys.process(*pid).is_some());
        if self.tree_pids.is_empty() {
            self.last_tree_scan = None;
            return AppStats::default();
        }
        let procs: Vec<Proc> = self
            .tree_pids
            .iter()
            .filter_map(|pid| self.sys.process(*pid))
            .map(|p| Proc {
                pid: p.pid().as_u32(),
                parent: p.parent().map(Pid::as_u32),
                name: p.name().to_string_lossy().into_owned(),
                cpu: p.cpu_usage(),
                bytes: process_bytes(p),
            })
            .collect();
        summarize(&procs, self.root, self.cores)
    }
}

#[cfg(windows)]
fn private_working_set(pid: u32) -> Option<u64> {
    use std::mem::{size_of, zeroed};
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2,
    };
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

    // SAFETY: OpenProcess returns null on failure; the handle is closed before returning.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return None;
    }
    let cb = u32::try_from(size_of::<PROCESS_MEMORY_COUNTERS_EX2>()).expect("struct size fits u32");
    // SAFETY: PROCESS_MEMORY_COUNTERS_EX2 is a plain repr(C) integer struct.
    let mut counters: PROCESS_MEMORY_COUNTERS_EX2 = unsafe { zeroed() };
    counters.cb = cb;
    // SAFETY: `counters` begins with the `PROCESS_MEMORY_COUNTERS` prefix and `cb` gives the full EX2 size.
    let ok = unsafe {
        K32GetProcessMemoryInfo(
            handle,
            (&raw mut counters).cast::<PROCESS_MEMORY_COUNTERS>(),
            cb,
        )
    };
    // SAFETY: `handle` came from OpenProcess above and is closed once.
    unsafe { CloseHandle(handle) };
    (ok != 0).then(|| u64::try_from(counters.PrivateWorkingSetSize).unwrap_or(u64::MAX))
}

fn process_bytes(p: &sysinfo::Process) -> u64 {
    #[cfg(windows)]
    if let Some(private) = private_working_set(p.pid().as_u32()) {
        return private;
    }
    p.memory()
}

/// Sums `root` and its descendants: WebView2 processes count as the view, `root` as the
/// app, anything else under it (git, ssh, sh…) as git.
#[must_use]
pub fn summarize(procs: &[Proc], root: u32, cores: f32) -> AppStats {
    let mut children: HashMap<u32, Vec<&Proc>> = HashMap::new();
    for p in procs {
        if let Some(parent) = p.parent.filter(|&parent| parent != p.pid) {
            children.entry(parent).or_default().push(p);
        }
    }
    let mut stats = AppStats::default();
    let mut cpu = 0.0;
    let mut todo: Vec<&Proc> = procs.iter().filter(|p| p.pid == root).collect();
    // A reused pid can name a dead parent's slot and close a loop.
    let mut seen = std::collections::HashSet::new();
    while let Some(p) = todo.pop() {
        if !seen.insert(p.pid) {
            continue;
        }
        cpu += p.cpu;
        if p.pid == root {
            stats.app_bytes += p.bytes;
        } else if p.name.eq_ignore_ascii_case("msedgewebview2.exe") {
            stats.view_bytes += p.bytes;
        } else {
            stats.git_bytes += p.bytes;
        }
        if let Some(kids) = children.get(&p.pid) {
            todo.extend(kids);
        }
    }
    stats.cpu = (cpu / cores.max(1.0)).clamp(0.0, 100.0);
    stats
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(pid: u32, parent: Option<u32>, name: &str, cpu: f32, bytes: u64) -> Proc {
        Proc {
            pid,
            parent,
            name: name.into(),
            cpu,
            bytes,
        }
    }

    #[test]
    fn sums_the_tree_and_splits_app_view_and_git() {
        let procs = [
            p(1, None, "explorer.exe", 50.0, 9_000),
            p(10, Some(1), "gitgud.exe", 20.0, 100),
            p(11, Some(10), "msedgewebview2.exe", 30.0, 200),
            p(12, Some(11), "msedgewebview2.exe", 10.0, 50),
            p(13, Some(10), "git.exe", 15.0, 30),
            p(14, Some(13), "git-remote-https.exe", 5.0, 7),
            p(20, Some(1), "msedgewebview2.exe", 99.0, 9_999),
        ];
        let s = summarize(&procs, 10, 4.0);
        assert!((s.cpu - 20.0).abs() < 1e-4, "{}", s.cpu);
        assert_eq!((s.app_bytes, s.view_bytes, s.git_bytes), (100, 250, 37));
    }

    #[test]
    fn survives_a_reused_pid_that_closes_a_loop() {
        let procs = [
            p(5, Some(9), "gitgud.exe", 1.0, 10),
            p(9, Some(5), "git.exe", 1.0, 20),
        ];
        let stats = summarize(&procs, 5, 1.0);
        assert_eq!((stats.app_bytes, stats.git_bytes), (10, 20));
    }

    #[test]
    fn caps_cpu_and_survives_a_missing_root_or_a_self_parent() {
        let procs = [p(5, Some(5), "gitgud.exe", 900.0, 1)];
        assert_eq!(summarize(&procs, 5, 8.0).cpu, 100.0);
        assert_eq!(summarize(&procs, 6, 8.0), AppStats::default());
    }

    #[test]
    fn samples_this_process_and_a_child() {
        let mut child = std::process::Command::new("ping")
            .args([if cfg!(windows) { "-n" } else { "-c" }, "30", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let mut monitor = ProcessMonitor::new(std::process::id()).unwrap();
        monitor.sample();
        std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL);
        let s = monitor.sample();
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(s.app_bytes > 0, "{s:?}");
        assert!(s.git_bytes > 0, "the child counts: {s:?}");
        assert!((0.0..=100.0).contains(&s.cpu), "{s:?}");
    }

    #[cfg(windows)]
    #[test]
    fn private_working_set_is_positive_and_within_working_set() {
        let pid = std::process::id();
        let priv_ws = private_working_set(pid).expect("current process private working set");
        let mut sys = System::new().unwrap();
        let sys_pid = Pid::from_u32(pid);
        sys.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[sys_pid]),
            false,
            ProcessRefreshKind::nothing().with_memory(),
        );
        let total_ws = sys.process(sys_pid).unwrap().memory();
        assert!(priv_ws > 0, "{priv_ws}");
        assert!(priv_ws <= total_ws, "private {priv_ws} > total {total_ws}");
    }
}
