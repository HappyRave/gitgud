use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;

use crate::app_stats::ProcessMonitor;
use crate::sync::lock;
use crate::traffic::{Moved, Traffic, traffic};

/// Time between samples while the window shows.
pub const EVERY: Duration = Duration::from_secs(2);
/// A hidden window is sampled one time in this many.
const HIDDEN_EVERY: u32 = 5;
/// How far back samples go.
pub const KEEP: Duration = Duration::from_secs(60 * 60);

/// gitgud's load at one moment.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct VitalsSample {
    /// Unix milliseconds.
    pub at: u64,
    /// Share of the whole machine since the sample before, 0–100.
    pub cpu: f32,
    pub app_bytes: u64,
    pub view_bytes: u64,
    pub git_bytes: u64,
    /// Bytes per second since the sample before.
    pub down: u64,
    pub up: u64,
}

/// Samples gitgud's load on a thread of its own and keeps the last hour.
#[derive(Default)]
pub struct Vitals {
    samples: Arc<Mutex<VecDeque<VitalsSample>>>,
    recorder: Mutex<Option<JoinHandle<()>>>,
}

impl Vitals {
    /// Starts sampling, unless it is under way: every [`EVERY`] while `shown` says the window
    /// shows, less often while it doesn't. The first sample is there on return.
    ///
    /// # Errors
    /// When the OS can't be queried for processes, or the thread can't start.
    pub fn record(&self, shown: impl Fn() -> bool + Send + 'static) -> Result<(), String> {
        let mut recorder = lock(&self.recorder);
        if recorder.as_ref().is_some_and(|r| !r.is_finished()) {
            return Ok(());
        }
        let mut sampler = Sampler::new(traffic())?;
        keep(&mut lock(&self.samples), sampler.sample());
        let samples = Arc::downgrade(&self.samples);
        let thread = std::thread::Builder::new()
            .name("gitgud-vitals".into())
            .spawn(move || {
                let mut skipped = 0;
                loop {
                    std::thread::sleep(EVERY);
                    let Some(samples) = samples.upgrade() else {
                        return;
                    };
                    skipped += 1;
                    if skipped >= HIDDEN_EVERY || shown() {
                        skipped = 0;
                        let sample = sampler.sample();
                        keep(&mut lock(&samples), sample);
                    }
                }
            })
            .map_err(|e| format!("cannot start sampling: {e}"))?;
        *recorder = Some(thread);
        Ok(())
    }

    /// The samples taken after `at` (Unix milliseconds), oldest first.
    #[must_use]
    pub fn since(&self, at: u64) -> Vec<VitalsSample> {
        let samples = lock(&self.samples);
        let from = samples.partition_point(|s| s.at <= at);
        samples.range(from..).copied().collect()
    }
}

fn keep(samples: &mut VecDeque<VitalsSample>, mut sample: VitalsSample) {
    // The clock was set back: `since` needs the samples in order.
    if let Some(last) = samples.back() {
        sample.at = sample.at.max(last.at + 1);
    }
    samples.push_back(sample);
    let oldest = sample
        .at
        .saturating_sub(u64::try_from(KEEP.as_millis()).unwrap_or(u64::MAX));
    while samples.front().is_some_and(|s| s.at < oldest) {
        samples.pop_front();
    }
}

struct Sampler {
    monitor: ProcessMonitor,
    traffic: Arc<Traffic>,
    last: (Instant, Moved),
}

impl Sampler {
    fn new(traffic: &Arc<Traffic>) -> Result<Self, String> {
        Ok(Self {
            monitor: ProcessMonitor::new(std::process::id())?,
            traffic: traffic.clone(),
            last: (Instant::now(), traffic.total()),
        })
    }

    fn sample(&mut self) -> VitalsSample {
        let stats = self.monitor.sample();
        let (now, total) = (Instant::now(), self.traffic.total());
        let (before, seen) = std::mem::replace(&mut self.last, (now, total));
        let elapsed = now.duration_since(before);
        VitalsSample {
            at: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX)),
            cpu: stats.cpu,
            app_bytes: stats.app_bytes,
            view_bytes: stats.view_bytes,
            git_bytes: stats.git_bytes,
            down: per_second(total.down - seen.down, elapsed),
            up: per_second(total.up - seen.up, elapsed),
        }
    }
}

fn per_second(bytes: u64, elapsed: Duration) -> u64 {
    let ms = elapsed.as_millis().max(1);
    u64::try_from(u128::from(bytes) * 1000 / ms).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::JobKind;

    fn at(at: u64) -> VitalsSample {
        VitalsSample {
            at,
            cpu: 0.0,
            app_bytes: 0,
            view_bytes: 0,
            git_bytes: 0,
            down: 0,
            up: 0,
        }
    }

    #[test]
    fn keeps_an_hour_in_order_and_hands_over_what_is_new() {
        let vitals = Vitals::default();
        let hour = 60 * 60 * 1000;
        for t in [1_000, 2_000, 1_500, hour + 1_500] {
            keep(&mut lock(&vitals.samples), at(t));
        }
        let times = |since| -> Vec<u64> { vitals.since(since).iter().map(|s| s.at).collect() };
        assert_eq!(times(0), [2_000, 2_001, hour + 1_500]);
        assert_eq!(times(2_000), [2_001, hour + 1_500]);
        assert!(times(hour + 1_500).is_empty());
    }

    #[test]
    fn a_sample_has_this_process_and_the_speed_since_the_last() {
        let traffic = Arc::new(Traffic::default());
        let mut sampler = Sampler::new(&traffic).unwrap();
        let first = sampler.sample();
        assert!(first.app_bytes > 0);
        assert_eq!(first.down, 0);

        traffic.count(None, JobKind::Update, Moved::down(4_000_000));
        sampler.last.0 = Instant::now().checked_sub(EVERY).unwrap();
        let next = sampler.sample();
        assert!((1_000_000..=2_000_000).contains(&next.down), "{next:?}");
        assert_eq!(sampler.sample().down, 0);
    }

    #[test]
    fn recording_twice_keeps_one_recorder_and_a_stopped_one_starts_again() {
        let vitals = Vitals::default();
        vitals.record(|| true).unwrap();
        vitals.record(|| true).unwrap();
        assert_eq!(vitals.since(0).len(), 1);

        *lock(&vitals.recorder) = Some(std::thread::spawn(|| {}));
        while !lock(&vitals.recorder).as_ref().unwrap().is_finished() {
            std::thread::yield_now();
        }
        vitals.record(|| true).unwrap();
        assert_eq!(vitals.since(0).len(), 2);
    }
}
