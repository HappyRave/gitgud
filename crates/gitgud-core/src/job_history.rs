use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::jobs::{Job, JobDetail, JobState};

/// Ended jobs are kept this long, except [`pinned`] ones.
pub const KEEP_MS: u64 = 7 * 24 * 60 * 60 * 1000;
/// Your ended jobs kept, newest first.
pub const KEEP_USER: usize = 200;
/// Background ended jobs kept, newest first: an auto fetch every 2 min would crowd out the rest.
pub const KEEP_BACKGROUND: usize = 50;
/// Log lines a job keeps on disk: its last ones.
pub const LOG_LINES_SAVED: usize = 500;

const VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct HistoryFile {
    version: u32,
    jobs: Vec<JobDetail>,
}

/// A failure of yours: kept until dismissed.
#[must_use]
pub fn pinned(job: &Job) -> bool {
    job.state == JobState::Failed && !job.background
}

/// Which of `ended` (newest first) stay: pinned ones, then the newest [`KEEP_USER`] of
/// yours and [`KEEP_BACKGROUND`] background ones that ended within [`KEEP_MS`] of `now`.
#[must_use]
pub fn keep(ended: &[&Job], now: u64) -> Vec<bool> {
    let (mut user, mut background) = (0, 0);
    ended
        .iter()
        .map(|job| {
            if pinned(job) {
                return true;
            }
            if job.ended_at.is_none_or(|t| now.saturating_sub(t) > KEEP_MS) {
                return false;
            }
            let (count, cap) = if job.background {
                (&mut background, KEEP_BACKGROUND)
            } else {
                (&mut user, KEEP_USER)
            };
            *count += 1;
            *count <= cap
        })
        .collect()
}

/// The ended jobs saved at `path`, newest first, with what [`keep`] drops left out.
/// A missing file is no jobs; an unreadable one is logged and read as none.
#[must_use]
pub fn load(path: &Path, now: u64) -> Vec<JobDetail> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
        Err(e) => {
            eprintln!(
                "gitgud: cannot read the job history {}: {e}",
                path.display()
            );
            return Vec::new();
        }
    };
    let file: HistoryFile = match serde_json::from_slice(&bytes) {
        Ok(file) => file,
        Err(e) => {
            eprintln!("gitgud: unreadable job history {}: {e}", path.display());
            return Vec::new();
        }
    };
    if file.version != VERSION {
        eprintln!(
            "gitgud: job history {} is version {}, not {VERSION}",
            path.display(),
            file.version
        );
        return Vec::new();
    }
    let jobs: Vec<JobDetail> = file
        .jobs
        .into_iter()
        .filter(|d| d.job.state.ended())
        .collect();
    let kept = keep(&jobs.iter().map(|d| &d.job).collect::<Vec<_>>(), now);
    jobs.into_iter()
        .zip(kept)
        .filter_map(|(d, k)| k.then_some(d))
        .map(|mut d| {
            // Repo ids belong to the session that ran the job.
            d.job.repo = None;
            d
        })
        .collect()
}

/// Writes `jobs` (newest first) to `path` whole, through a temporary file, each log cut to its
/// last [`LOG_LINES_SAVED`] lines.
///
/// # Errors
/// The write or rename failing.
pub fn save(path: &Path, jobs: Vec<JobDetail>) -> std::io::Result<()> {
    let jobs = jobs
        .into_iter()
        .map(|mut d| {
            let extra = d.log.len().saturating_sub(LOG_LINES_SAVED);
            d.log.drain(..extra);
            d.log_dropped += extra as u64;
            d.job.progress = None;
            d
        })
        .collect();
    let bytes = serde_json::to_vec(&HistoryFile {
        version: VERSION,
        jobs,
    })?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}
