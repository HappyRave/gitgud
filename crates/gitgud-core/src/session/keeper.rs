use std::collections::HashSet;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread::Scope;
use std::time::{Duration, Instant};

use serde::Serialize;

use super::upkeep::{prune_disk_cache, warm_guid_index};
use super::{Opened, Session, lock, opened};
use crate::jobs::{JobKind, JobSpec};
use crate::lfs::{self, LfsLock};
use crate::overlap::{Overlap, OverlapFile, Risk};
use crate::partial_lfs::{FollowCheck, Followed, SceneShare, Share};
use crate::repo::Error;
use crate::scene_watch::UnityScenesWatcher;

/// How long to wait before looking again at a step whose last run is still going.
const STILL_BUSY: Duration = Duration::from_millis(500);

/// What may need the keeper's attention.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Wake {
    /// Another repo is shown, or none.
    Shown,
    /// The repo was refreshed: a write, a fetch, an outside change.
    Changed,
    /// Unity opened a scene.
    Scenes,
    /// The locks have to be read again.
    Locks,
}

/// What the repo's view shows of the keeper's work.
#[derive(Debug, Serialize, specta::Type)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum News {
    /// The background fetch is in.
    Refs {
        opened: Opened,
    },
    /// The overlap radar's reading; `fresh` holds the won't-merge files not told before.
    Overlap {
        overlap: Option<Overlap>,
        fresh: Vec<OverlapFile>,
    },
    /// What the followed scenes miss.
    #[serde(rename_all = "camelCase")]
    Follow {
        to_download: Share,
        /// It is above the limit and wasn't told before: ask.
        ask: bool,
        /// Scenes open in Unity that aren't followed, and the ones not offered before.
        offers: Vec<SceneShare>,
        fresh: Vec<SceneShare>,
    },
    /// A download the scenes asked for ended.
    Followed {
        followed: Followed,
    },
    FollowFailed {
        error: Error,
    },
    CheckingLocks,
    /// `None` when the server couldn't be asked: the last ones stand.
    Locks {
        locks: Option<Vec<LfsLock>>,
    },
}

/// The keeper's delays.
#[derive(Debug, Clone, Copy)]
pub struct Pace {
    /// How long refreshes must settle before the LFS follow check.
    pub settle: Duration,
    /// As `settle`, for the overlap radar: a save storm costs one read.
    pub radar: Duration,
    /// Between background fetches of the shown repo (R11 Q3, Max: "2 minutes"); debug builds
    /// take `GITGUD_FETCH_EVERY` (seconds) for e2e.
    pub fetch: Duration,
}

impl Default for Pace {
    fn default() -> Self {
        Self {
            settle: Duration::from_millis(250),
            radar: Duration::from_millis(1500),
            fetch: Duration::from_secs(crate::debug_env("GITGUD_FETCH_EVERY").unwrap_or(120)),
        }
    }
}

/// Looks after one open repo while it is the shown one: fetches in the background, reads the
/// LFS locks and the overlap radar, and downloads what a partial repo's scenes miss.
pub struct Keeper {
    id: u32,
    wakes: Receiver<Wake>,
    pub pace: Pace,
}

/// When each step is due, `None` when nothing asked for it.
#[derive(Default)]
struct Due {
    follow: Option<Instant>,
    radar: Option<Instant>,
    locks: Option<Instant>,
    fetch: Option<Instant>,
}

impl Due {
    fn next(&self) -> Option<Instant> {
        [self.follow, self.radar, self.locks, self.fetch]
            .into_iter()
            .flatten()
            .min()
    }
}

/// One kind of work, on its own thread so a slow one holds up nothing else.
#[derive(Default)]
struct Lane(AtomicBool);

struct Leave<'a>(&'a AtomicBool);

impl Drop for Leave<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

impl Lane {
    /// Whether nothing runs here now; while something does, what is `due` after it waits a
    /// moment more.
    fn is_free_for(&self, due: &mut Option<Instant>) -> bool {
        let busy = self.0.load(Ordering::Acquire);
        let now = Instant::now();
        if busy && due.is_some_and(|at| at <= now) {
            *due = Some(now + STILL_BUSY);
        }
        !busy
    }

    /// Runs `work` when it is `due`, and says whether it did; looks again a moment later while
    /// the last run still goes.
    fn run<'s, 'e>(
        &'e self,
        scope: &'s Scope<'s, 'e>,
        due: &mut Option<Instant>,
        work: impl FnOnce() -> Result<(), Error> + Send + 's,
    ) -> bool {
        let now = Instant::now();
        if due.take_if(|at| *at <= now).is_none() {
            return false;
        }
        if self.0.swap(true, Ordering::AcqRel) {
            *due = Some(now + STILL_BUSY);
            return false;
        }
        scope.spawn(move || {
            let _leave = Leave(&self.0);
            match work() {
                // Closed meanwhile, or a newer run took over.
                Ok(()) | Err(Error::UnknownRepo(_) | Error::Cancelled) => {}
                Err(e) => eprintln!("gitgud: background work: {e}"),
            }
        });
        true
    }
}

impl Keeper {
    /// Runs until the repo is closed, giving `tell` what its view has to show.
    pub fn run(self, session: &Session, tell: &(dyn Fn(News) + Sync)) {
        let Self { id, wakes, pace } = self;
        let work = Work {
            session,
            id,
            tell,
            told: Mutex::default(),
        };
        let [follow, radar, locks, fetch] = [(); 4].map(|()| Lane::default());
        let opened = Instant::now();
        let mut due = Due {
            follow: Some(opened + pace.settle),
            radar: Some(opened + pace.radar),
            ..Due::default()
        };
        let mut shown = false;
        let mut had_locks = false;
        std::thread::scope(|s| {
            loop {
                let next = if shown { due.next() } else { None };
                let woken = match next {
                    None => wakes.recv().map(Some).ok(),
                    Some(at) => {
                        match wakes.recv_timeout(at.saturating_duration_since(Instant::now())) {
                            Ok(wake) => Some(Some(wake)),
                            Err(RecvTimeoutError::Timeout) => Some(None),
                            Err(RecvTimeoutError::Disconnected) => None,
                        }
                    }
                };
                let Some(first) = woken else {
                    return;
                };
                let now = Instant::now();
                for wake in first.into_iter().chain(wakes.try_iter()) {
                    match wake {
                        Wake::Shown => {
                            let was = std::mem::replace(&mut shown, session.shows(id));
                            if shown && !was {
                                due.fetch = Some(now + pace.fetch);
                                // What changed while hidden, once the tab is drawn.
                                due.follow = due.follow.map(|at| at.max(now + pace.settle));
                                due.radar = due.radar.map(|at| at.max(now + pace.radar));
                            }
                        }
                        Wake::Changed => {
                            due.follow = Some(now + pace.settle);
                            due.radar = Some(now + pace.radar);
                        }
                        Wake::Scenes => due.follow = Some(now),
                        Wake::Locks => due.locks = Some(now),
                    }
                }
                if !shown {
                    continue;
                }
                if due.follow.is_some_and(|at| at <= now) {
                    let has_locks = session.supports_locks(id);
                    if has_locks && !had_locks {
                        due.locks = Some(now);
                    }
                    had_locks = has_locks;
                }
                if fetch.run(s, &mut due.fetch, || work.fetch(pace)) {
                    due.fetch = Some(now + pace.fetch);
                }
                if fetch.is_free_for(&mut due.follow) {
                    follow.run(s, &mut due.follow, || work.follow());
                }
                radar.run(s, &mut due.radar, || work.radar());
                locks.run(s, &mut due.locks, || work.locks());
            }
        });
    }
}

/// The steps themselves, and what was told already.
struct Work<'a> {
    session: &'a Session,
    id: u32,
    tell: &'a (dyn Fn(News) + Sync),
    told: Mutex<Told>,
}

impl Work<'_> {
    fn fetch(&self, pace: Pace) -> Result<(), Error> {
        let Self { session, id, .. } = *self;
        let slot = session.get(id)?.slot;
        if slot.folder.writing.try_lock().is_err() {
            return Ok(());
        }
        // A little under the pace, so a tick that comes early still counts.
        let min_age = pace.fetch.as_secs().saturating_sub(10);
        if !session.background_refresh(id, min_age)? {
            return Ok(());
        }
        (self.tell)(News::Refs {
            opened: opened(id, &session.get(id)?),
        });
        slot.wake(Wake::Locks);
        // After the fetch has shown: downloading LFS files can take minutes.
        slot.wake(Wake::Scenes);
        if session.prefetches_lfs(id) {
            session.prefetch_upstream_lfs(id)?;
        }
        Ok(())
    }

    fn radar(&self) -> Result<(), Error> {
        let overlap = self.session.overlap(self.id)?;
        let fresh = lock(&self.told).heads_ups(overlap.as_ref());
        (self.tell)(News::Overlap { overlap, fresh });
        Ok(())
    }

    fn locks(&self) -> Result<(), Error> {
        let Self { session, id, .. } = *self;
        if !session.supports_locks(id) {
            return Ok(());
        }
        (self.tell)(News::CheckingLocks);
        let spec = JobSpec::new(JobKind::Lfs, "Check LFS locks")
            .background()
            .uncancellable();
        let read = session.repo_job(id, spec).and_then(|spec| {
            session.as_job(spec, |job| {
                job.start();
                session.lfs_locks(id)
            })
        });
        let (locks, failed) = match read {
            Ok(locks) => (Some(locks), None),
            Err(e) => (None, Some(e)),
        };
        (self.tell)(News::Locks { locks });
        failed.map_or(Ok(()), Err)
    }

    /// Downloads what a partial repo's scenes miss when it is under the limit, asks above it.
    fn follow(&self) -> Result<(), Error> {
        let Self { session, id, .. } = *self;
        let open = session.get(id)?;
        // What runs now may bring it: its end refreshes the repo, which comes back here.
        if session.network_busy(&open.slot.root_key) {
            return Ok(());
        }
        let check = session.lfs_follow_check(id)?;
        let step = lock(&self.told).follow(&check);
        (self.tell)(News::Follow {
            to_download: check.to_download,
            ask: step.download == Some(Download::Ask),
            offers: check.offers,
            fresh: step.offers,
        });
        if step.download != Some(Download::Now) {
            return Ok(());
        }
        let free = !session.network_busy(&open.slot.root_key) && open.repo.ensure_idle().is_ok();
        let downloaded = free.then(|| session.lfs_partial_update(id, None, Some(check.ask_above)));
        match downloaded {
            Some(Ok(followed)) => (self.tell)(News::Followed {
                followed: Followed {
                    plan: None,
                    ..followed
                },
            }),
            not_done => {
                lock(&self.told).forget_download(check.to_download);
                if let Some(Err(error)) = not_done {
                    (self.tell)(News::FollowFailed { error });
                }
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Download {
    Now,
    /// Above the limit.
    Ask,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct FollowStep {
    download: Option<Download>,
    offers: Vec<SceneShare>,
}

/// What the view was told already: each download, scene offer and heads-up comes once.
#[derive(Default)]
struct Told(HashSet<String>);

fn download_key(share: Share) -> String {
    format!("download:{}:{}", share.files, share.bytes)
}

impl Told {
    fn follow(&mut self, check: &FollowCheck) -> FollowStep {
        let missing = check.to_download;
        let download = (check.partial && missing.files > 0 && self.0.insert(download_key(missing)))
            .then_some(if missing.bytes <= check.ask_above {
                Download::Now
            } else {
                Download::Ask
            });
        let offers = check
            .offers
            .iter()
            .filter(|o| o.alone.files > 0 && self.0.insert(format!("scene:{}", o.path)))
            .cloned()
            .collect();
        FollowStep { download, offers }
    }

    fn forget_download(&mut self, share: Share) {
        self.0.remove(&download_key(share));
    }

    /// Won't-merge files, again when a newer commit changes them (R11 Q4: the others stay marks).
    fn heads_ups(&mut self, overlap: Option<&Overlap>) -> Vec<OverlapFile> {
        let files = overlap.map_or(&[][..], |o| &o.files);
        files
            .iter()
            .filter(|f| {
                f.risk == Risk::WontMerge
                    && self
                        .0
                        .insert(format!("file:{}@{}", f.path, f.newest_commit))
            })
            .cloned()
            .collect()
    }
}

/// The repo on screen, and what its keeper may do.
#[derive(Debug, Clone, Copy)]
pub(super) struct Shown {
    id: u32,
    /// Download the upstream's LFS files after the background fetch.
    lfs_prefetch: bool,
}

impl Session {
    /// The keeper of repo `id`, for [`Keeper::run`] on a thread of its own.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or [`Error::Read`] when Unity's open scenes can't be watched.
    pub fn keeper(&self, id: u32) -> Result<Keeper, Error> {
        let open = self.get(id)?;
        let (wake, wakes) = mpsc::channel();
        let scenes = wake.clone();
        let watcher = UnityScenesWatcher::start(open.repo.root(), move || {
            let _ = scenes.send(Wake::Scenes);
        })?;
        *lock(&open.slot.scenes) = watcher;
        *lock(&open.slot.keeper) = Some(wake);
        Ok(Keeper {
            id,
            wakes,
            pace: Pace::default(),
        })
    }

    /// Repo `id` is the one on screen: its keeper works, the others' rest. Answers whether
    /// this is the first time since it opened.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`].
    pub fn show(&self, id: u32, lfs_prefetch: bool) -> Result<bool, Error> {
        let open = self.get(id)?;
        let first = !open.slot.shown.swap(true, Ordering::SeqCst);
        if first {
            warm_guid_index(&self.jobs, &open.repo);
            prune_disk_cache(&self.jobs, &open.repo);
        }
        let slot = open.slot;
        let before = lock(&self.shown).replace(Shown { id, lfs_prefetch });
        if let Some(before) = before
            && before.id != id
            && let Ok(open) = self.get(before.id)
        {
            open.slot.wake(Wake::Shown);
        }
        slot.wake(Wake::Shown);
        Ok(first)
    }

    /// Repo `id` left the screen; nothing when another one took its place already.
    pub fn hide(&self, id: u32) {
        if lock(&self.shown).take_if(|s| s.id == id).is_some()
            && let Ok(open) = self.get(id)
        {
            open.slot.wake(Wake::Shown);
        }
    }

    /// Reads repo `id`'s LFS locks again, in the background.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`].
    pub fn refresh_locks(&self, id: u32) -> Result<(), Error> {
        self.get(id)?.slot.wake(Wake::Locks);
        Ok(())
    }

    fn shows(&self, id: u32) -> bool {
        lock(&self.shown).is_some_and(|s| s.id == id)
    }

    fn prefetches_lfs(&self, id: u32) -> bool {
        lock(&self.shown).is_some_and(|s| s.id == id && s.lfs_prefetch)
    }

    fn supports_locks(&self, id: u32) -> bool {
        let (Ok(open), Ok(git)) = (self.get(id), self.git()) else {
            return false;
        };
        lfs::supports_locks(&git, &open.repo)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::mpsc::Receiver;

    use super::*;
    use crate::testing::TestRepo;

    const SOON: Duration = Duration::from_secs(10);
    const QUIET: Duration = Duration::from_millis(400);

    fn share(bytes: u64, files: usize) -> Share {
        Share { bytes, files }
    }

    fn scene(path: &str, alone: Share) -> SceneShare {
        SceneShare {
            path: path.into(),
            build: false,
            on: false,
            edited: false,
            open: true,
            alone,
        }
    }

    fn check(to_download: Share) -> FollowCheck {
        FollowCheck {
            partial: true,
            to_download,
            offers: Vec::new(),
            ask_above: 1000,
        }
    }

    fn overlap(risk: Risk, commit: &str) -> Overlap {
        Overlap {
            against: vec!["origin/main".into()],
            files: vec![OverlapFile {
                path: "a.png".into(),
                risk,
                on: "origin/main".into(),
                trunk: false,
                authors: vec!["Ana".into()],
                commits: 1,
                newest: 0,
                newest_commit: commit.into(),
                dirty: true,
            }],
        }
    }

    #[test]
    fn a_lane_says_whether_it_started_and_looks_again_later_while_busy() {
        let lane = Lane::default();
        let (release, held) = mpsc::channel::<()>();
        std::thread::scope(|s| {
            let now = Instant::now();
            let mut due = Some(now + SOON);
            assert!(!lane.run(s, &mut due, || Ok(())), "not due yet");
            due = Some(now);
            assert!(lane.run(s, &mut due, move || {
                let _ = held.recv();
                Ok(())
            }));
            assert_eq!(due, None);
            due = Some(now);
            assert!(!lane.run(s, &mut due, || Ok(())), "the first still goes");
            assert!(due.is_some_and(|at| at > now));

            // Another lane's step waits for this one: a time already past would spin.
            due = Some(now);
            assert!(!lane.is_free_for(&mut due));
            assert!(due.is_some_and(|at| at > Instant::now()));
            drop(release);
        });
        let mut due = Some(Instant::now());
        let kept = due;
        assert!(lane.is_free_for(&mut due));
        assert_eq!(due, kept);
    }

    #[test]
    fn a_download_is_started_or_asked_about_once_per_amount() {
        let mut told = Told::default();
        let mut step = |c: &FollowCheck| told.follow(c).download;
        assert_eq!(step(&check(share(1000, 1))), Some(Download::Now));
        assert_eq!(step(&check(share(1000, 1))), None);
        assert_eq!(step(&check(share(1001, 2))), Some(Download::Ask));
        assert_eq!(step(&check(share(0, 0))), None);
        let whole = FollowCheck {
            partial: false,
            ..check(share(5, 1))
        };
        assert_eq!(step(&whole), None);

        told.forget_download(share(1000, 1));
        assert_eq!(
            told.follow(&check(share(1000, 1))).download,
            Some(Download::Now),
            "one that failed is tried again"
        );
    }

    #[test]
    fn a_scene_open_in_unity_is_offered_once_and_never_with_nothing_to_get() {
        let mut told = Told::default();
        let check = FollowCheck {
            offers: vec![
                scene("Sam.unity", share(10, 1)),
                scene("Empty.unity", share(0, 0)),
            ],
            ..check(share(0, 0))
        };
        assert_eq!(told.follow(&check).offers, [check.offers[0].clone()]);
        assert!(told.follow(&check).offers.is_empty());
    }

    #[test]
    fn a_file_that_wont_merge_is_told_once_per_commit_on_the_other_side() {
        let mut told = Told::default();
        assert_eq!(
            told.heads_ups(Some(&overlap(Risk::WontMerge, "c1"))).len(),
            1
        );
        assert_eq!(
            told.heads_ups(Some(&overlap(Risk::WontMerge, "c1"))).len(),
            0
        );
        assert_eq!(
            told.heads_ups(Some(&overlap(Risk::WontMerge, "c2"))).len(),
            1
        );
        assert_eq!(
            told.heads_ups(Some(&overlap(Risk::MayConflict, "c3")))
                .len(),
            0
        );
        assert!(told.heads_ups(None).is_empty());
    }

    /// A session keeping `repo` at a fast pace, and the news it tells.
    fn kept(repo: &TestRepo, fetch: Duration) -> (Arc<Session>, u32, Receiver<News>) {
        let session = Arc::new(Session::default());
        let id = session.open_watched(repo.path(), |_| {}).unwrap().id;
        let mut keeper = session.keeper(id).unwrap();
        keeper.pace = Pace {
            settle: Duration::from_millis(10),
            radar: Duration::from_millis(20),
            fetch,
        };
        let (tx, rx) = mpsc::channel();
        let tx = Mutex::new(tx);
        let s = session.clone();
        std::thread::spawn(move || {
            keeper.run(&s, &|news| {
                let _ = lock(&tx).send(news);
            });
        });
        (session, id, rx)
    }

    fn wait<T>(news: &Receiver<News>, mut f: impl FnMut(News) -> Option<T>) -> T {
        let until = Instant::now() + SOON;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            if let Some(found) = f(news.recv_timeout(left).expect("news")) {
                return found;
            }
        }
    }

    fn with_origin() -> (TestRepo, TestRepo, tempfile::TempDir) {
        let bare = tempfile::tempdir().unwrap();
        let url = bare.path().join("o.git");
        let url = url.to_str().unwrap();
        let mine = TestRepo::init();
        mine.write("a.bin", "a\0").commit_all("a");
        mine.git(&["init", "-q", "--bare", "-b", "main", url]);
        mine.git(&["remote", "add", "origin", url]);
        mine.git(&["push", "-q", "-u", "origin", "main"]);
        let theirs = TestRepo::init();
        theirs.git(&["remote", "add", "origin", url]);
        theirs.git(&["fetch", "-q", "origin"]);
        theirs.git(&["reset", "-q", "--hard", "origin/main"]);
        (mine, theirs, bare)
    }

    #[test]
    fn the_shown_repo_is_fetched_and_a_file_changed_on_both_sides_told_once() {
        let (mine, theirs, _bare) = with_origin();
        theirs.write("a.bin", "theirs\0").commit_all("theirs");
        theirs.git(&["push", "-q", "origin", "HEAD:main"]);
        mine.write("a.bin", "mine\0");

        let (session, id, news) = kept(&mine, Duration::from_millis(50));
        assert!(news.recv_timeout(QUIET).is_err(), "nothing while hidden");
        let version = session.get(id).unwrap().graph_version;
        session.show(id, false).unwrap();

        let moved = wait(&news, |n| match n {
            News::Refs { opened } => Some(opened),
            _ => None,
        });
        assert_eq!(moved.graph_version, version + 1);
        let fresh = wait(&news, |n| match n {
            News::Overlap { fresh, .. } if !fresh.is_empty() => Some(fresh),
            _ => None,
        });
        assert_eq!(fresh[0].path, "a.bin");

        session.refresh(id).unwrap();
        let again = wait(&news, |n| match n {
            News::Overlap { fresh, overlap } => Some((fresh, overlap)),
            _ => None,
        });
        assert!(again.0.is_empty() && again.1.unwrap().files.len() == 1);

        session.hide(id);
        while news.recv_timeout(QUIET).is_ok() {}
        session.refresh(id).unwrap();
        assert!(news.recv_timeout(QUIET).is_err(), "hidden again");
    }

    #[test]
    fn a_repo_taking_the_screen_puts_the_other_to_rest_and_closing_ends_its_keeper() {
        let repo = TestRepo::init();
        repo.write("a.txt", "a\n").commit_all("a");
        let (session, id, news) = kept(&repo, SOON);
        session.show(id, false).unwrap();
        wait(&news, |n| matches!(n, News::Overlap { .. }).then_some(()));

        let other = TestRepo::init();
        other.write("b.txt", "b\n").commit_all("b");
        let second = session.open(other.path()).unwrap().id;
        session.show(second, false).unwrap();
        session.hide(id);
        assert!(
            session.shows(second),
            "hiding the old one leaves the new one"
        );
        session.show(second, true).unwrap();
        assert!(session.prefetches_lfs(second));
        assert!(!session.prefetches_lfs(id));

        session.close(id).unwrap();
        let until = Instant::now() + SOON;
        while !matches!(
            news.recv_timeout(Duration::from_millis(50)),
            Err(RecvTimeoutError::Disconnected)
        ) {
            assert!(Instant::now() < until, "the keeper is still there");
        }
    }

    #[test]
    fn a_stopped_merge_holds_the_background_fetch() {
        let (mine, theirs, _bare) = with_origin();
        theirs.write("a.bin", "theirs\0").commit_all("theirs");
        theirs.git(&["push", "-q", "origin", "HEAD:main"]);
        mine.git(&["checkout", "-q", "-b", "side"]);
        mine.write("a.bin", "side\0").commit_all("side");
        mine.git(&["checkout", "-q", "main"]);
        mine.write("a.bin", "main\0").commit_all("main");
        assert!(!mine.git_ok(&["merge", "side"]));

        let (session, id, news) = kept(&mine, Duration::from_millis(50));
        session.show(id, false).unwrap();
        let until = Instant::now() + Duration::from_secs(1);
        while Instant::now() < until {
            if let Ok(News::Refs { .. }) = news.recv_timeout(QUIET) {
                panic!("fetched during a merge");
            }
        }
        // And it does fetch once the merge is over, so the quiet above meant something.
        session.merge_abort(id).unwrap();
        wait(&news, |n| matches!(n, News::Refs { .. }).then_some(()));
    }
}
