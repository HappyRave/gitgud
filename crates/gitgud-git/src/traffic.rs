use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, mpsc};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::atomic_file::write_atomic;
use crate::file_lock::FileLock;
use crate::jobs::{self, JobKind};
use crate::paths::path_key;
use crate::sync::lock;

const VERSION: u32 = 1;
/// Days of totals kept, today included.
pub const KEEP_DAYS: i64 = 30;
/// Totals are saved at most this often.
const SAVE_EVERY: Duration = Duration::from_secs(5);

/// Bytes that came in and went out.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct Moved {
    pub down: u64,
    pub up: u64,
}

impl Moved {
    #[must_use]
    pub fn down(bytes: u64) -> Self {
        Self { down: bytes, up: 0 }
    }

    #[must_use]
    pub fn up(bytes: u64) -> Self {
        Self { down: 0, up: bytes }
    }

    #[must_use]
    pub fn sum(self) -> u64 {
        self.down.saturating_add(self.up)
    }

    fn add(&mut self, other: Self) {
        self.down = self.down.saturating_add(other.down);
        self.up = self.up.saturating_add(other.up);
    }
}

/// What gitgud moved for one repo (`root` is `None` for gitgud's own updates).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RepoTraffic {
    pub root: Option<String>,
    pub today: Moved,
    /// The last [`KEEP_DAYS`] days, today included.
    pub month: Moved,
    /// The kind of job that moved the most today.
    pub most: Option<KindTraffic>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct KindTraffic {
    pub kind: JobKind,
    pub moved: Moved,
}

/// One day of one repo's jobs of one kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Entry {
    /// Days since 1970 on the local calendar.
    day: i64,
    root: Option<String>,
    kind: JobKind,
    #[serde(flatten)]
    moved: Moved,
}

impl Entry {
    fn repo_key(&self) -> Option<String> {
        self.root.as_deref().map(path_key)
    }
}

#[derive(Serialize, Deserialize)]
struct File {
    version: u32,
    days: Vec<Entry>,
}

static TRAFFIC: LazyLock<Arc<Traffic>> = LazyLock::new(Arc::default);

/// What this gitgud moves.
#[must_use]
pub fn traffic() -> &'static Arc<Traffic> {
    &TRAFFIC
}

/// Counts what a git command run in `dir` moved, for this thread's job. The threads of "Fetch
/// visible" have none: theirs is a plain fetch of the repo at `dir`.
pub(crate) fn count_command(dir: Option<&Path>, moved: Moved) {
    let (kind, root) = jobs::current().map_or((JobKind::Fetch, None), |j| j.kind_and_root());
    let root = root.or_else(|| dir.map(|d| d.display().to_string()));
    TRAFFIC.count(root.as_deref(), kind, moved);
}

/// Counts the bytes gitgud moves, and keeps [`KEEP_DAYS`] days of totals per repo. The second
/// lock is held by the save under way.
#[derive(Default)]
pub struct Traffic(Mutex<State>, Mutex<()>);

#[derive(Default)]
struct State {
    /// Since gitgud started.
    total: Moved,
    saved: Vec<Entry>,
    unsaved: Vec<Entry>,
    /// Being added to the file, and not yet in `saved`.
    saving: Vec<Entry>,
    path: Option<PathBuf>,
    changes: Option<mpsc::Sender<()>>,
}

impl Traffic {
    /// Counts `moved` for a job of `kind` on the repo at `root`.
    pub fn count(&self, root: Option<&str>, kind: JobKind, moved: Moved) {
        self.count_on(local_day(), root, kind, moved);
    }

    fn count_on(&self, day: i64, root: Option<&str>, kind: JobKind, moved: Moved) {
        if moved.sum() == 0 {
            return;
        }
        let mut state = lock(&self.0);
        state.total.add(moved);
        merge(
            &mut state.unsaved,
            Entry {
                day,
                root: root.map(str::to_owned),
                kind,
                moved,
            },
        );
        if let Some(changes) = &state.changes
            && changes.send(()).is_err()
        {
            eprintln!("gitgud: the network totals writer stopped");
        }
    }

    /// Bytes moved since gitgud started.
    #[must_use]
    pub fn total(&self) -> Moved {
        lock(&self.0).total
    }

    /// Each repo's totals, the busiest of the month first.
    #[must_use]
    pub fn repos(&self) -> Vec<RepoTraffic> {
        self.repos_on(local_day())
    }

    fn repos_on(&self, today: i64) -> Vec<RepoTraffic> {
        let mut days = {
            let state = lock(&self.0);
            let mut days = state.saved.clone();
            for entry in state.saving.iter().chain(&state.unsaved) {
                merge(&mut days, entry.clone());
            }
            days
        };
        prune(&mut days, today);
        let mut repos: Vec<(Option<String>, RepoTraffic)> = Vec::new();
        for entry in days {
            let key = entry.repo_key();
            let at = repos
                .iter()
                .position(|(k, _)| *k == key)
                .unwrap_or_else(|| {
                    repos.push((
                        key,
                        RepoTraffic {
                            root: entry.root.clone(),
                            today: Moved::default(),
                            month: Moved::default(),
                            most: None,
                        },
                    ));
                    repos.len() - 1
                });
            let repo = &mut repos[at].1;
            repo.month.add(entry.moved);
            if entry.day == today {
                repo.today.add(entry.moved);
                if repo.most.is_none_or(|m| m.moved.sum() < entry.moved.sum()) {
                    repo.most = Some(KindTraffic {
                        kind: entry.kind,
                        moved: entry.moved,
                    });
                }
            }
        }
        repos.sort_by_key(|(_, r)| std::cmp::Reverse(r.month.sum()));
        repos.into_iter().map(|(_, r)| r).collect()
    }

    /// Loads the totals saved at `path` and saves them there from now on, on a thread of its own.
    pub fn keep(self: &Arc<Self>, path: PathBuf) {
        let saved = match load(&path) {
            Ok(saved) => saved,
            Err(e) => {
                eprintln!("gitgud: network totals won't be saved: {e}");
                return;
            }
        };
        let (tx, rx) = mpsc::channel();
        {
            let mut state = lock(&self.0);
            state.saved = saved;
            state.path = Some(path);
            state.changes = Some(tx);
        }
        let traffic = Arc::downgrade(self);
        let writer = std::thread::Builder::new()
            .name("gitgud-traffic".into())
            .spawn(move || {
                while rx.recv().is_ok() {
                    let due = Instant::now() + SAVE_EVERY;
                    while rx
                        .recv_timeout(due.saturating_duration_since(Instant::now()))
                        .is_ok()
                    {}
                    let Some(traffic) = traffic.upgrade() else {
                        return;
                    };
                    traffic.save();
                }
            });
        if let Err(e) = writer {
            lock(&self.0).changes = None;
            eprintln!("gitgud: cannot start the network totals writer: {e}");
        }
    }

    /// Adds what was counted since the last save to the file, which another gitgud may have
    /// written to meanwhile.
    pub fn save(&self) {
        let _one_at_a_time = lock(&self.1);
        let Some((path, pending)) = self.start_saving() else {
            return;
        };
        let written = save_to(&path, &pending, local_day());
        let mut state = lock(&self.0);
        state.saving.clear();
        match written {
            Ok(days) => state.saved = days,
            Err(e) => {
                eprintln!("gitgud: cannot save the network totals: {e}");
                for entry in pending {
                    merge(&mut state.unsaved, entry);
                }
            }
        }
    }

    fn start_saving(&self) -> Option<(PathBuf, Vec<Entry>)> {
        let mut state = lock(&self.0);
        let path = state.path.clone().filter(|_| !state.unsaved.is_empty())?;
        state.saving = std::mem::take(&mut state.unsaved);
        Some((path, state.saving.clone()))
    }
}

impl Drop for Traffic {
    fn drop(&mut self) {
        self.save();
    }
}

/// The days saved at `path` with `new` added and the old ones dropped, as written back.
fn save_to(path: &Path, new: &[Entry], today: i64) -> Result<Vec<Entry>, String> {
    let _lock = FileLock::acquire(
        &path.with_extension("lock"),
        "another gitgud is saving its network totals",
    )
    .map_err(|e| e.to_string())?;
    let mut days = load(path)?;
    let mut index: std::collections::HashMap<(i64, JobKind, Option<String>), usize> = days
        .iter()
        .enumerate()
        .map(|(i, d)| ((d.day, d.kind, d.repo_key()), i))
        .collect();
    for entry in new {
        let k = (entry.day, entry.kind, entry.repo_key());
        if let Some(&i) = index.get(&k) {
            days[i].moved.add(entry.moved);
        } else {
            index.insert(k, days.len());
            days.push(entry.clone());
        }
    }
    prune(&mut days, today);
    let file = File {
        version: VERSION,
        days,
    };
    let bytes = serde_json::to_vec(&file).map_err(|e| e.to_string())?;
    write_atomic(path, &bytes, false).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(file.days)
}

/// The days saved at `path`: none for a missing file or a broken one, which is logged.
///
/// # Errors
/// The file can't be read, or a newer gitgud wrote it.
fn load(path: &Path) -> Result<Vec<Entry>, String> {
    #[derive(Deserialize)]
    struct Version {
        version: u32,
    }
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    if let Ok(Version { version }) = serde_json::from_slice(&bytes)
        && version != VERSION
    {
        return Err(format!(
            "{} is version {version}, not {VERSION}",
            path.display()
        ));
    }
    Ok(serde_json::from_slice::<File>(&bytes).map_or_else(
        |e| {
            eprintln!("gitgud: unreadable network totals {}: {e}", path.display());
            Vec::new()
        },
        |file| file.days,
    ))
}

fn merge(days: &mut Vec<Entry>, entry: Entry) {
    let key = entry.repo_key();
    match days
        .iter_mut()
        .find(|d| d.day == entry.day && d.kind == entry.kind && d.repo_key() == key)
    {
        Some(day) => day.moved.add(entry.moved),
        None => days.push(entry),
    }
}

fn prune(days: &mut Vec<Entry>, today: i64) {
    days.retain(|d| d.day > today - KEEP_DAYS);
}

fn local_day() -> i64 {
    let now = gix::date::Time::now_local_or_utc();
    (now.seconds + i64::from(now.offset)).div_euclid(86_400)
}

/// The bytes on one of git's transfer lines so far ("Receiving objects: 16% (…), 295.00 MiB |
/// 30.80 MiB/s"). Git leaves them out of a transfer too small to be worth it.
fn transferred(line: &str) -> Option<Moved> {
    let line = line.trim();
    let (moved, rest): (fn(u64) -> Moved, _) =
        if let Some(rest) = line.strip_prefix("Receiving objects:") {
            (Moved::down, rest)
        } else {
            (Moved::up, line.strip_prefix("Writing objects:")?)
        };
    let (_, rest) = rest.split_once("), ")?;
    let (size, _) = rest.split_once(" | ")?;
    let (number, unit) = size.trim().split_once(' ')?;
    let unit = match unit {
        "bytes" | "byte" => 1.0,
        "KiB" => 1024.0,
        "MiB" => 1024.0 * 1024.0,
        "GiB" => 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    let number: f64 = number.parse().ok()?;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Some(moved((number * unit) as u64))
}

/// Turns git's running byte counts into what each line adds.
#[derive(Default)]
pub(crate) struct TransferMeter {
    seen: Moved,
}

impl TransferMeter {
    /// What `line` adds to the lines before it.
    pub(crate) fn line(&mut self, line: &str) -> Option<Moved> {
        let now = transferred(line)?;
        let more = Moved {
            down: grown(self.seen.down, now.down),
            up: grown(self.seen.up, now.up),
        };
        // The next remote of a `fetch --all` counts from zero again.
        self.seen = if line.trim_end().ends_with("done.") {
            Moved::default()
        } else {
            now
        };
        Some(more)
    }
}

fn grown(before: u64, now: u64) -> u64 {
    now.checked_sub(before).unwrap_or(now)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIB: u64 = 1024 * 1024;

    #[test]
    fn reads_the_bytes_off_git_s_transfer_lines() {
        for (line, moved) in [
            (
                "Receiving objects:  16% (579112/3619449), 295.00 MiB | 30.80 MiB/s",
                Some(Moved::down(295 * MIB)),
            ),
            (
                "Writing objects: 100% (3/3), 209 bytes | 209.00 KiB/s, done.",
                Some(Moved::up(209)),
            ),
            (
                "Receiving objects: 100% (9/9), 1.50 GiB | 9.00 MiB/s, done.",
                Some(Moved::down(1536 * MIB)),
            ),
            ("Receiving objects: 100% (5/5), done.", None),
            ("Writing objects: 100% (5/5), done.", None),
            ("Resolving deltas: 100% (8/8), 1.00 MiB | 1.00 MiB/s", None),
            ("remote: Counting objects: 100% (20/20), done.", None),
        ] {
            assert_eq!(transferred(line), moved, "{line:?}");
        }
    }

    #[test]
    fn a_meter_adds_up_to_what_each_remote_sent() {
        let mut meter = TransferMeter::default();
        let sum: u64 = [
            "Receiving objects:  10% (1/10), 1.00 MiB | 1.00 MiB/s",
            "Receiving objects:  50% (5/10), 3.00 MiB | 1.00 MiB/s",
            "Receiving objects: 100% (10/10), 4.00 MiB | 1.00 MiB/s, done.",
            "Receiving objects:  90% (9/10), 6.00 MiB | 1.00 MiB/s",
            "Receiving objects: 100% (10/10), 7.00 MiB | 1.00 MiB/s, done.",
        ]
        .iter()
        .filter_map(|l| meter.line(l))
        .map(|m| m.down)
        .sum();
        assert_eq!(sum, 11 * MIB);
    }

    #[test]
    fn totals_split_by_repo_and_day_and_name_the_biggest_kind() {
        let t = Traffic::default();
        t.count_on(100, Some("C:/boat"), JobKind::Lfs, Moved::down(50));
        t.count_on(100, Some("C:/boat"), JobKind::Push, Moved::up(20));
        t.count_on(99, Some("C:/boat"), JobKind::Fetch, Moved::down(500));
        t.count_on(
            100 - KEEP_DAYS,
            Some("C:/boat"),
            JobKind::Fetch,
            Moved::down(9),
        );
        t.count_on(100, Some("C:/tiny"), JobKind::Fetch, Moved::down(1));
        t.count_on(100, None, JobKind::Update, Moved::down(2));
        let repos = t.repos_on(100);
        let roots: Vec<_> = repos.iter().map(|r| r.root.as_deref()).collect();
        assert_eq!(roots, [Some("C:/boat"), None, Some("C:/tiny")]);
        assert_eq!(repos[0].today, Moved { down: 50, up: 20 });
        assert_eq!(repos[0].month, Moved { down: 550, up: 20 });
        assert_eq!(repos[0].most.unwrap().kind, JobKind::Lfs);
        assert_eq!(t.total(), Moved { down: 562, up: 20 });
        assert_eq!(t.repos_on(101)[0].today, Moved::default());
    }

    #[cfg(windows)]
    #[test]
    fn a_repo_written_two_ways_is_one_repo() {
        let t = Traffic::default();
        t.count_on(1, Some(r"C:\Boat"), JobKind::Fetch, Moved::down(1));
        t.count_on(1, Some("c:/boat"), JobKind::Fetch, Moved::down(2));
        assert_eq!(t.repos_on(1).len(), 1);
    }

    #[test]
    fn two_gitguds_add_to_the_same_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("traffic.json");
        let (a, b) = (Arc::new(Traffic::default()), Arc::new(Traffic::default()));
        a.keep(path.clone());
        b.keep(path.clone());
        a.count(Some("C:/boat"), JobKind::Fetch, Moved::down(3));
        b.count(Some("C:/boat"), JobKind::Fetch, Moved::down(4));
        a.save();
        b.save();
        a.save();
        assert_eq!(b.repos()[0].today.down, 7);

        let next = Arc::new(Traffic::default());
        next.keep(path);
        assert_eq!(next.repos()[0].today.down, 7);
        assert_eq!(next.total(), Moved::default(), "of an earlier run");
    }

    #[test]
    fn what_is_being_saved_still_counts() {
        let dir = tempfile::tempdir().unwrap();
        let t = Arc::new(Traffic::default());
        t.keep(dir.path().join("traffic.json"));
        t.count(Some("C:/boat"), JobKind::Fetch, Moved::down(3));
        let _under_way = t.start_saving().unwrap();
        t.count(Some("C:/boat"), JobKind::Fetch, Moved::down(4));
        assert_eq!(t.repos()[0].today.down, 7);
    }

    #[test]
    fn a_newer_file_is_left_alone_and_a_broken_one_starts_over() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("traffic.json");
        let newer = r#"{"version":2,"days":{}}"#;
        std::fs::write(&path, newer).unwrap();
        let t = Arc::new(Traffic::default());
        t.keep(path.clone());
        t.count(None, JobKind::Update, Moved::down(1));
        t.save();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), newer);

        std::fs::write(&path, "{ nope").unwrap();
        let t = Arc::new(Traffic::default());
        t.keep(path.clone());
        t.count(None, JobKind::Update, Moved::down(1));
        t.save();
        assert_eq!(load(&path).unwrap().len(), 1);
    }
}
