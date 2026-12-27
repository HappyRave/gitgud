use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use crate::progress::{ByteProgress, LfsProgress, Progress};

/// How long [`Rate`] looks back.
const RATE_WINDOW: Duration = Duration::from_secs(5);

/// How often an LFS transfer reports its bytes.
const BYTES_EVERY: Duration = Duration::from_millis(250);

/// Transfer speed over the last few seconds.
#[derive(Debug, Default)]
struct Rate {
    samples: VecDeque<(Instant, u64)>,
}

impl Rate {
    /// Records `done` bytes at `now`; returns bytes per second once a second of
    /// samples exists.
    fn sample(&mut self, now: Instant, done: u64) -> Option<u64> {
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
    fn progress(&mut self, now: Instant, done: u64, total: u64) -> ByteProgress {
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

/// The state of a `git lfs fetch`: files from its meter, bytes from its
/// `GIT_LFS_PROGRESS` lines (one per file, bytes of that file so far).
#[derive(Debug)]
pub(crate) struct LfsDownload {
    files_done: u64,
    files_total: u64,
    bytes_total: u64,
    per_file: HashMap<String, u64>,
    rate: Rate,
    last_report: Option<Instant>,
}

impl LfsDownload {
    /// A download of `files` files and `bytes` bytes (0 when unknown).
    pub(crate) fn new(files: u64, bytes: u64) -> Self {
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
    pub(crate) fn meter(&mut self, done: u64, total: u64) {
        self.files_done = done;
        if self.files_total == 0 {
            self.files_total = total;
        }
    }

    /// A `GIT_LFS_PROGRESS` line. Returns the bytes it downloaded since the file's last one.
    pub(crate) fn file(&mut self, line: &LfsProgress) -> u64 {
        let seen = self.per_file.entry(line.current_file.clone()).or_default();
        let before = *seen;
        *seen = (*seen).max(line.bytes_done);
        let more = *seen - before;
        crate::jobs::lfs_file(line, before);
        if line.state == "download" { more } else { 0 }
    }

    /// Whether a byte update is worth sending at `now`.
    pub(crate) fn due(&self, now: Instant) -> bool {
        self.last_report
            .is_none_or(|at| now.duration_since(at) >= BYTES_EVERY)
    }

    /// The download as it stands at `now`.
    pub(crate) fn progress(&mut self, now: Instant) -> Progress {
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
    pub(crate) fn finished(&mut self, now: Instant) -> Progress {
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

/// State of a `git lfs pre-push` upload parsed from `GIT_LFS_PROGRESS` lines.
#[derive(Debug, Default)]
pub(crate) struct LfsUpload {
    pub(crate) files_done: u64,
    files_total: u64,
    per_file: HashMap<String, (u64, u64)>,
    rate: Rate,
    last_report: Option<Instant>,
}

impl LfsUpload {
    /// Records one `GIT_LFS_PROGRESS` line. Returns the bytes uploaded since the file's last one,
    /// `None` when it isn't an `"upload"` line.
    pub(crate) fn file(&mut self, line: &LfsProgress) -> Option<u64> {
        if line.state != "upload" {
            return None;
        }
        self.files_done = self.files_done.max(line.files_done);
        self.files_total = self.files_total.max(line.files_total);
        let entry = self.per_file.entry(line.current_file.clone()).or_default();
        let before = entry.0;
        crate::jobs::lfs_file(line, before);
        entry.0 = before.max(line.bytes_done);
        entry.1 = entry.1.max(line.bytes_total);
        Some(entry.0 - before)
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

fn percent_of(done: u64, total: u64) -> u8 {
    if total == 0 {
        return 0;
    }
    u8::try_from((done.saturating_mul(100) / total).min(100)).unwrap_or(100)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lfs_line(file: &str, bytes_done: u64) -> LfsProgress {
        LfsProgress {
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
        assert_eq!(d.file(&lfs_line("a.png", 400)), 400);
        assert_eq!(d.file(&lfs_line("b.png", 100)), 100);
        assert_eq!(d.file(&lfs_line("a.png", 1_000)), 600);
        // A late, smaller line for a file never moves it back.
        assert_eq!(d.file(&lfs_line("a.png", 900)), 0);
        let from_disk = LfsProgress {
            state: "checkout".into(),
            ..lfs_line("a.png", 1_000)
        };
        assert_eq!(LfsDownload::new(1, 1_000).file(&from_disk), 0);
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
    fn lfs_upload_sums_bytes_across_uploaded_files() {
        let t0 = Instant::now();
        let mut up = LfsUpload::default();
        assert_eq!(up.file(&lfs_line("ignored.bin", 100)), None);
        let more = up.file(&LfsProgress {
            state: "upload".into(),
            files_done: 1,
            files_total: 2,
            bytes_done: 300,
            bytes_total: 1_000,
            current_file: "a.bin".into(),
        });
        assert_eq!(more, Some(300));
        let mid = up.progress(t0);
        assert_eq!(mid.phase, "Uploading LFS files");
        assert_eq!((mid.done, mid.total, mid.percent), (1, 2, 50));
        assert_eq!(mid.bytes.as_ref().unwrap().total, 0);

        let more = up.file(&LfsProgress {
            state: "upload".into(),
            files_done: 1,
            files_total: 2,
            bytes_done: 700,
            bytes_total: 1_000,
            current_file: "b.bin".into(),
        });
        assert_eq!(more, Some(700));
        let with_total = up.progress(t0 + Duration::from_millis(300));
        assert_eq!(with_total.percent, 50);
        assert_eq!(with_total.bytes.as_ref().unwrap().done, 1_000);
        assert_eq!(with_total.bytes.as_ref().unwrap().total, 2_000);
    }
}
