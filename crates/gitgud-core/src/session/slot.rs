use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Instant;

use super::keeper::Wake;
use super::lock;
use super::status::{CachedStatus, FileStamp};
use crate::graph::Graph;
use crate::history::{Action, PlanPrediction};
use crate::image::Version;
use crate::partial_lfs::FollowCheck;
use crate::repo::Repo;
use crate::scene_watch::UnityScenesWatcher;
use crate::task::Cancel;
use crate::watch::{PausedRefs, RepoWatcher};

/// What a plan prediction depends on: HEAD, onto, base and each step's (id, action).
pub(super) type PlanKey = (gix::ObjectId, gix::ObjectId, String, Vec<(String, Action)>);

/// A repository with its graph. Cheap to clone; a refresh swaps in a new graph
/// while readers keep the old one.
#[derive(Clone)]
pub struct OpenRepo {
    pub repo: Arc<Repo>,
    pub graph: Arc<Graph>,
    pub graph_version: u32,
    pub(super) config_stamp: FileStamp,
    pub(super) config_hash: Option<u64>,
    pub(super) slot: Arc<RepoSlot>,
}

/// What gitgud keeps for one open repo, whichever graph it shows. Closing the repo drops it.
#[derive(Default)]
pub(super) struct RepoSlot {
    pub root_key: PathBuf,
    pub folder: Arc<Folder>,
    pub status: Mutex<Option<CachedStatus>>,
    /// One status read at a time: whoever asks meanwhile takes what it kept.
    pub reading_status: Mutex<()>,
    /// The repo was on screen since it opened.
    pub shown: AtomicBool,
    /// `None` for a repo opened without watching it.
    pub watcher: Mutex<Option<RepoWatcher>>,
    pub scenes: Mutex<Option<UnityScenesWatcher>>,
    /// Wakes the repo's keeper, which ends when this goes.
    pub keeper: Mutex<Option<Sender<Wake>>>,
    /// The graph with the history plan drawn in.
    pub preview: Mutex<Option<Arc<Graph>>>,
    /// The last plan prediction, by HEAD, onto, base and each step's (id, action): a new
    /// message changes no tree.
    pub predicted: Mutex<Option<(PlanKey, PlanPrediction)>>,
    pub prediction: Newest,
    pub lfs_plan: Newest,
    /// The keeper's own plans, so they never cancel one you asked for.
    pub follow_plan: Newest,
    pub warming: Newest,
    pub scene_lfs: NewestOfTwo,
    /// Find in history's file paths.
    pub finding: Newest,
    /// The walk over the ignored folders.
    pub measuring: Newest,
    /// The last follow check, by [`crate::partial_lfs::follow_key`].
    pub lfs_follow: Mutex<Option<(String, FollowCheck)>>,
    lfs_fetches: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    pub auto_fetched: Mutex<Option<Instant>>,
}

/// What every id open on the same folder shares (a reloaded window opens its repos again).
#[derive(Default)]
pub(super) struct Folder {
    /// One write at a time: the op log records before and after states.
    pub writing: Mutex<()>,
    /// One refresh at a time, so a slower one can't put back an older graph.
    pub refreshing: Mutex<()>,
    /// The repo in use now; a config change swaps it.
    pub live: Mutex<Weak<Repo>>,
}

/// Work where only the newest run counts: starting one cancels the one before.
#[derive(Default)]
pub(super) struct Newest(Mutex<Option<Cancel>>);

impl Newest {
    pub fn start(&self, cancel: &Cancel) {
        if let Some(older) = lock(&self.0).replace(cancel.clone()) {
            older.cancel();
        }
    }

    pub(super) fn stop(&self) {
        if let Some(running) = lock(&self.0).take() {
            running.cancel();
        }
    }
}

/// As [`Newest`], for the two versions a comparison shows side by side: each keeps its newest
/// run, and a third version cancels the older of the two.
#[derive(Default)]
pub(super) struct NewestOfTwo(Mutex<Vec<(Version, Cancel)>>);

impl NewestOfTwo {
    pub fn start(&self, version: &Version, cancel: &Cancel) {
        let mut runs = lock(&self.0);
        let same = runs.iter().position(|(v, _)| v == version);
        if let Some(older) = same.or((runs.len() == 2).then_some(0)) {
            runs.remove(older).1.cancel();
        }
        runs.push((version.clone(), cancel.clone()));
    }

    fn stop(&self) {
        for (_, running) in lock(&self.0).drain(..) {
            running.cancel();
        }
    }
}

impl RepoSlot {
    pub fn new(root_key: PathBuf, folder: Arc<Folder>) -> Self {
        Self {
            root_key,
            folder,
            ..Self::default()
        }
    }

    /// `f` on the watcher, if the repo is watched.
    pub fn watch<T>(&self, f: impl FnOnce(&RepoWatcher) -> T) -> Option<T> {
        lock(&self.watcher).as_ref().map(f)
    }

    pub fn watched(&self) -> bool {
        lock(&self.watcher).is_some()
    }

    /// Tells the view to read the repo again, as after an outside change.
    pub fn report_change(&self) {
        self.watch(RepoWatcher::report);
    }

    pub fn pause_refs(&self) -> Option<PausedRefs> {
        self.watch(RepoWatcher::pause_refs)
    }

    pub fn wake(&self, wake: Wake) {
        if let Some(keeper) = &*lock(&self.keeper) {
            let _ = keeper.send(wake);
        }
    }

    /// The gate to wait at before downloading LFS object `oid`, so two requests don't race on it.
    pub fn fetch_gate(self: &Arc<Self>, oid: &str) -> FetchGate {
        let gate = lock(&self.lfs_fetches)
            .entry(oid.to_owned())
            .or_default()
            .clone();
        FetchGate {
            slot: self.clone(),
            oid: oid.to_owned(),
            gate,
        }
    }

    /// Stops the watching and the work under way. Work that still holds the slot ends by itself.
    pub fn shut(&self) {
        lock(&self.watcher).take();
        lock(&self.scenes).take();
        lock(&self.keeper).take();
        self.prediction.stop();
        self.lfs_plan.stop();
        self.follow_plan.stop();
        self.warming.stop();
        self.scene_lfs.stop();
        self.finding.stop();
        self.measuring.stop();
    }
}

/// See [`RepoSlot::fetch_gate`]; the last one to leave takes the gate away.
pub(super) struct FetchGate {
    slot: Arc<RepoSlot>,
    oid: String,
    gate: Arc<Mutex<()>>,
}

impl FetchGate {
    pub fn wait(&self) -> MutexGuard<'_, ()> {
        lock(&self.gate)
    }
}

impl Drop for FetchGate {
    fn drop(&mut self) {
        let mut gates = lock(&self.slot.lfs_fetches);
        if Arc::strong_count(&self.gate) == 2 {
            gates.remove(&self.oid);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_sides_of_a_comparison_download_until_another_one_opens() {
        let runs = NewestOfTwo::default();
        let start = |version: Version| {
            let cancel = Cancel::default();
            runs.start(&version, &cancel);
            cancel
        };
        let stopped = |all: [&Cancel; 4]| all.map(Cancel::is_cancelled);

        let before = start(Version::Parent("a".into()));
        let after = start(Version::Commit("a".into()));
        let again = start(Version::Commit("a".into()));
        let next = Cancel::default();
        assert_eq!(
            stopped([&before, &after, &again, &next]),
            [false, true, false, false]
        );
        runs.start(&Version::Parent("b".into()), &next);
        assert_eq!(
            stopped([&before, &after, &again, &next]),
            [true, true, false, false]
        );
        runs.stop();
        assert_eq!(stopped([&before, &after, &again, &next]), [true; 4]);
    }

    #[test]
    fn closing_a_repo_stops_everything_running_for_it() {
        let slot = RepoSlot::default();
        let runs = [(); 7].map(|()| Cancel::default());
        slot.prediction.start(&runs[0]);
        slot.lfs_plan.start(&runs[1]);
        slot.follow_plan.start(&runs[2]);
        slot.warming.start(&runs[3]);
        slot.finding.start(&runs[4]);
        slot.measuring.start(&runs[5]);
        slot.scene_lfs.start(&Version::Head, &runs[6]);
        slot.shut();
        assert_eq!(runs.each_ref().map(Cancel::is_cancelled), [true; 7]);
    }
}
