use std::sync::{Arc, TryLockError};
use std::time::Instant;

use super::keeper::Wake;
use super::slot::{Folder, RepoSlot};
use super::status::{
    InvalidateOnDrop, add_edits_since, patch_status_entries, status_key, status_rules_stamp,
};
use super::{OpenRepo, Opened, Session, config_stamp, lock, opened};
use crate::cli::GitCli;
use crate::config;
use crate::jobs::{self, JobKind, JobSpec};
use crate::oplog::OpLog;
use crate::repo::{self, Error, Repo, Status};
use crate::watch::{self, RepoWatcher, WatchDelta};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum RefreshKind {
    Full,
    RefsOnly,
}

/// Which work-tree/index paths an exclusive operation changed.
/// Only explicit [`Touched::None`] allows reusing a cached status when rules/HEAD match.
pub(super) enum Touched {
    None,
    /// HEAD and the index at most: git wrote no work-tree file itself. An index `restored` from
    /// a copy may have stat data to catch up.
    Index {
        restored: bool,
    },
    Paths(Vec<String>),
    Unknown,
}

impl Session {
    /// Re-reads a repository after something changed it. The graph is rebuilt only
    /// when a ref or HEAD moved, the working copy turned clean or dirty, or the
    /// graph order changed. The answer carries the new state.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or a read error.
    pub fn refresh(&self, id: u32) -> Result<Opened, Error> {
        let slot = self.get(id)?.slot;
        let (mut opened, status) = self.refresh_slot(id, &slot, RefreshKind::Full, false)?;
        slot.wake(Wake::Changed);
        opened.state = Some(match status {
            Some((read, status)) => self.state_with(id, read, status, false)?,
            None => self.repo_state(id)?,
        });
        Ok(opened)
    }

    pub(super) fn refresh_inner(
        &self,
        id: u32,
        kind: RefreshKind,
        force_reload: bool,
    ) -> Result<Opened, Error> {
        let slot = self.get(id)?.slot;
        let (opened, _) = self.refresh_slot(id, &slot, kind, force_reload)?;
        slot.wake(Wake::Changed);
        Ok(opened)
    }

    /// Also answers the status it read, with the number that read has among the
    /// [`crate::repo_state::RepoState`]s.
    fn refresh_slot(
        &self,
        id: u32,
        slot: &Arc<RepoSlot>,
        kind: RefreshKind,
        force_reload: bool,
    ) -> Result<(Opened, Option<(u32, Status)>), Error> {
        let started = Instant::now();
        if kind == RefreshKind::Full {
            slot.watch(RepoWatcher::catch_up);
        }
        let _one_refresh = lock(&slot.folder.refreshing);
        // Read after the lock: a refresh that just finished may have swapped it.
        let open = self.get(id)?;
        if kind == RefreshKind::Full {
            let metas_moved = slot.watch(|w| lock(&w.dirty()).take_metas_moved());
            crate::caches::invalidate_worktree_caches(&open.repo, metas_moved.unwrap_or(true));
        }
        let stamp = config_stamp(&open.repo);
        let stamp_changed = stamp != open.config_stamp;
        let new_hash = if force_reload || stamp_changed {
            config::config_meaningful_hash(&open.repo)
        } else {
            open.config_hash
        };
        let reload =
            force_reload || (stamp_changed && (new_hash.is_none() || new_hash != open.config_hash));
        let repo = if reload {
            let fresh_repo = repo::open(open.repo.root())?;
            fresh_repo.carry_over_from(&open.repo);
            let arc = Arc::new(fresh_repo);
            *lock(&slot.folder.live) = Arc::downgrade(&arc);
            arc
        } else {
            open.repo.clone()
        };
        let mut status = None;
        let dirty = match kind {
            RefreshKind::Full => {
                if slot.watched() {
                    let read = self.next_state_read();
                    let (_, read_status) =
                        status.insert((read, self.read_status_cached(&open, &repo)?));
                    !read_status.entries.is_empty()
                } else {
                    repo.is_dirty()?
                }
            }
            RefreshKind::RefsOnly => open.graph.asked_wip(),
        };
        let order = self.graph_order();
        let Some(fresh_graph) = open.graph.refresh(&repo, dirty, order)? else {
            if reload || stamp_changed {
                let updated = OpenRepo {
                    repo,
                    config_stamp: stamp,
                    config_hash: new_hash,
                    ..open
                };
                let mut opened = self.replace(id, updated)?;
                opened.refs_moved = stamp_changed;
                return Ok((opened, status));
            }
            return Ok((opened(id, &open), status));
        };
        let (final_stamp, final_hash) = if reload {
            (config_stamp(&repo), config::config_meaningful_hash(&repo))
        } else {
            (stamp, new_hash)
        };
        let fresh = OpenRepo {
            config_stamp: final_stamp,
            config_hash: final_hash,
            repo,
            graph: Arc::new(fresh_graph),
            graph_version: open.graph_version + 1,
            slot: slot.clone(),
        };
        let refs_moved = !open.graph.same_refs(&fresh.graph);
        if refs_moved {
            self.keep_commit_graph(&fresh);
        }
        let mut opened = self.replace(id, fresh)?;
        opened.refs_moved = refs_moved || stamp_changed;
        self.record_timing(
            match kind {
                RefreshKind::Full => "refresh",
                RefreshKind::RefsOnly => "refresh_refs",
            },
            started,
        );
        Ok((opened, status))
    }

    /// Runs a git write on repository `id` with the watcher paused, records it in
    /// the op log as `action` (Ctrl+Z undoes it), then refreshes.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Git`] when git is unusable, or the write's error.
    pub fn write(
        &self,
        id: u32,
        action: &str,
        op: impl FnOnce(&Repo, &GitCli) -> Result<(), Error>,
    ) -> Result<Opened, Error> {
        self.write_with(id, action, |open, git| {
            OpLog::for_repo(&open.repo).record(&open.repo, git, action, || op(&open.repo, git))?;
            Ok(action)
        })
    }

    /// As [`Session::write`], for an action that moves refs and no file: the status is kept
    /// unless HEAD moved.
    pub(super) fn write_refs(
        &self,
        id: u32,
        action: &str,
        op: impl FnOnce(&Repo, &GitCli) -> Result<(), Error>,
    ) -> Result<Opened, Error> {
        self.write_refs_with(id, action, |open, git| {
            OpLog::for_repo(&open.repo).record(&open.repo, git, action, || op(&open.repo, git))?;
            Ok(action)
        })
    }

    /// As [`Session::write`], for an action that moves HEAD and the index and no file, as a
    /// commit does. Files its hooks write are seen by the watcher.
    pub(super) fn write_index(
        &self,
        id: u32,
        action: &str,
        op: impl FnOnce(&Repo, &GitCli) -> Result<(), Error>,
    ) -> Result<Opened, Error> {
        let started = Instant::now();
        self.exclusive_job(id, action, false, |open, git| {
            OpLog::for_repo(&open.repo).record(&open.repo, git, action, || op(&open.repo, git))?;
            Ok(((), Touched::Index { restored: false }))
        })?;
        self.record_timing(action, started);
        self.refresh(id)
    }

    pub(super) fn write_paths(
        &self,
        id: u32,
        action: &str,
        paths: &[String],
        op: impl FnOnce(&Repo, &GitCli) -> Result<(), Error>,
    ) -> Result<Opened, Error> {
        self.write_with_paths(id, action, |open, git| {
            OpLog::for_repo(&open.repo).record(&open.repo, git, action, || op(&open.repo, git))?;
            Ok((action, paths.to_vec()))
        })
    }

    /// Runs `f` as [`Session::exclusive`] does, records its time under the action it names,
    /// then refreshes.
    pub(super) fn write_with<A: AsRef<str>>(
        &self,
        id: u32,
        title: &str,
        f: impl FnOnce(&OpenRepo, &GitCli) -> Result<A, Error>,
    ) -> Result<Opened, Error> {
        let started = Instant::now();
        let action = self.exclusive_job(id, title, false, |open, git| {
            Ok((f(open, git)?, Touched::Unknown))
        })?;
        self.record_timing(action.as_ref(), started);
        self.refresh(id)
    }

    /// As [`Session::write_with`], for an action that moves refs and no file.
    pub(super) fn write_refs_with<A: AsRef<str>>(
        &self,
        id: u32,
        title: &str,
        f: impl FnOnce(&OpenRepo, &GitCli) -> Result<A, Error>,
    ) -> Result<Opened, Error> {
        let started = Instant::now();
        let action = self.exclusive_no_files(id, title, f)?;
        self.record_timing(action.as_ref(), started);
        self.refresh(id)
    }

    /// As [`Session::write_with`], `f` also naming the paths it wrote.
    pub(super) fn write_with_paths<A: AsRef<str>>(
        &self,
        id: u32,
        title: &str,
        f: impl FnOnce(&OpenRepo, &GitCli) -> Result<(A, Vec<String>), Error>,
    ) -> Result<Opened, Error> {
        let started = Instant::now();
        let action = self.exclusive_job(id, title, false, |open, git| {
            let (value, paths) = f(open, git)?;
            Ok((value, Touched::Paths(paths)))
        })?;
        self.record_timing(action.as_ref(), started);
        self.refresh(id)
    }

    /// As [`Session::write`], for an action that can lose work-tree content in
    /// `paths`: the work tree is snapshotted first, so Ctrl+Z gets it back.
    ///
    /// # Errors
    /// As [`Session::write`], or a snapshot error (then `op` doesn't run).
    pub fn write_destructive(
        &self,
        id: u32,
        action: &str,
        paths: &[String],
        op: impl FnOnce(&Repo, &GitCli) -> Result<(), Error>,
    ) -> Result<Opened, Error> {
        self.write_with_paths(id, action, |open, git| {
            OpLog::for_repo(&open.repo).record_destructive(
                &open.repo,
                git,
                action,
                paths,
                || op(&open.repo, git),
            )?;
            Ok((action, paths.to_vec()))
        })
    }

    /// As [`Session::write_destructive`], computing `paths` under the write lock
    /// to avoid TOCTOU races with concurrent writes or external edits.
    ///
    /// # Errors
    /// As [`Session::write_destructive`], or `prepare`'s error.
    pub fn write_destructive_with(
        &self,
        id: u32,
        action: &str,
        prepare: impl FnOnce(&Repo, &GitCli) -> Result<Vec<String>, Error>,
        op: impl FnOnce(&Repo, &GitCli) -> Result<(), Error>,
    ) -> Result<Opened, Error> {
        self.write_with(id, action, |open, git| {
            let paths = prepare(&open.repo, git)?;
            OpLog::for_repo(&open.repo).record_destructive(
                &open.repo,
                git,
                action,
                &paths,
                || op(&open.repo, git),
            )?;
            Ok(action)
        })
    }

    /// Runs `f` as the only write on repo `id`, with its watcher paused, as a
    /// write job called `title` (or part of the job this thread already runs).
    /// Drops the cached status unless callers use [`Session::exclusive_no_files`].
    pub(super) fn exclusive<T>(
        &self,
        id: u32,
        title: &str,
        f: impl FnOnce(&OpenRepo, &GitCli) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.exclusive_job(id, title, false, |open, git| {
            Ok((f(open, git)?, Touched::Unknown))
        })
    }

    /// As [`Session::exclusive`], for metadata-only operations that touch no worktree/index files.
    pub(super) fn exclusive_no_files<T>(
        &self,
        id: u32,
        title: &str,
        f: impl FnOnce(&OpenRepo, &GitCli) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.exclusive_job(id, title, false, |open, git| {
            Ok((f(open, git)?, Touched::None))
        })
    }

    /// As [`Session::exclusive_no_files`], for background metadata-only work.
    pub(super) fn exclusive_background_no_files<T>(
        &self,
        id: u32,
        title: &str,
        f: impl FnOnce(&OpenRepo, &GitCli) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.exclusive_job(id, title, true, |open, git| {
            Ok((f(open, git)?, Touched::None))
        })
    }

    /// Whether a write is under way in an open repo.
    pub fn writing(&self) -> bool {
        let busy = |folder: &Arc<Folder>| {
            matches!(folder.writing.try_lock(), Err(TryLockError::WouldBlock))
        };
        self.folders().iter().any(busy)
    }

    /// Waits for the writes under way in the open repos.
    pub fn wait_for_writes(&self) {
        for folder in self.folders() {
            drop(lock(&folder.writing));
        }
    }

    fn folders(&self) -> Vec<Arc<Folder>> {
        let open = self.lock();
        open.values().map(|o| o.slot.folder.clone()).collect()
    }

    pub(super) fn exclusive_job<T>(
        &self,
        id: u32,
        title: &str,
        background: bool,
        f: impl FnOnce(&OpenRepo, &GitCli) -> Result<(T, Touched), Error>,
    ) -> Result<T, Error> {
        if jobs::current().is_some() {
            return self.exclusive_inner(id, f);
        }
        let kind = if background {
            JobKind::Maintenance
        } else {
            JobKind::Write
        };
        let mut spec = self.repo_job(id, JobSpec::new(kind, title).uncancellable())?;
        spec.background = background;
        self.as_job(spec, |job| {
            job.start();
            self.exclusive_inner(id, f)
        })
    }

    fn exclusive_inner<T>(
        &self,
        id: u32,
        f: impl FnOnce(&OpenRepo, &GitCli) -> Result<(T, Touched), Error>,
    ) -> Result<T, Error> {
        let slot = self.get(id)?.slot;
        let git = self.git()?;
        let one_writer = lock(&slot.folder.writing);
        let open = self.get(id)?;
        let (dirty, _paused) = slot.watch(|w| (w.dirty(), w.pause())).unzip();
        let key_before = status_key(&open.repo);
        let rules_before = status_rules_stamp(&open.repo);
        let prev_cache = if let Some(d) = &dirty {
            lock(&slot.status).clone().filter(|c| {
                c.key == key_before && lock(d).changes_since(c.epoch) == WatchDelta::Unchanged
            })
        } else {
            None
        };
        // Only worth it when it's the index the kept status was read against.
        let index_before = prev_cache
            .as_ref()
            .and_then(|_| open.repo.cached_index().ok())
            .filter(|_| status_key(&open.repo) == key_before);
        let (mut invalidate, enter_epoch) = InvalidateOnDrop::new(&slot.status, dirty.clone());
        let (value, touched) = f(&open, &git).inspect_err(|_| {
            // git moved something before failing: the view has to look. Changed files
            // are reported by the watcher itself.
            if status_key(&open.repo) != key_before {
                slot.report_change();
            }
        })?;
        let mut refresh_stats = None;
        if !matches!(touched, Touched::None) {
            open.repo.invalidate_index_cache();
        }
        // Before anything is read: a move meanwhile leaves a key that no longer matches.
        let key_after = status_key(&open.repo);
        let same_rules = || status_rules_stamp(&open.repo) == rules_before;
        let restored = matches!(touched, Touched::Index { restored: true });
        let may_move_head = matches!(touched, Touched::Index { .. });
        let candidate = match touched {
            Touched::Unknown => None,
            Touched::Paths(paths) if paths.is_empty() => None,
            Touched::None => (key_after == key_before && same_rules()).then_some(Vec::new()),
            Touched::Index { .. } => index_before
                .filter(|_| same_rules())
                .and_then(|before| open.repo.restaged_since(&before).ok().flatten()),
            Touched::Paths(paths) => Some(paths),
        };
        if let (Some(mut cached), Some(dirty_arc), Some(mut patched_paths)) =
            (prev_cache, dirty, candidate)
            && let Some(seen_epoch) = add_edits_since(&mut patched_paths, &dirty_arc, enter_epoch)
            && patched_paths.len() <= watch::MAX_PATCH_PATHS
            && patched_paths.iter().all(|p| watch::is_incremental_path(p))
        {
            let head_moved = !key_after.same_head(&cached.key);
            let head_followed = !head_moved
                || may_move_head
                    && key_after.same_branch(&cached.key)
                    && follow_head(&open.repo, &mut cached.status).is_ok();
            // An empty pathspec would scan everything: nothing to patch then.
            let patched = if !head_followed {
                None
            } else if patched_paths.is_empty() {
                Some(false)
            } else {
                open.repo
                    .status_entries_of_checked(&patched_paths)
                    .ok()
                    .map(|(fresh, has_stale_stats)| {
                        patch_status_entries(&mut cached.status.entries, &patched_paths, fresh);
                        has_stale_stats
                    })
            };
            if let Some(has_stale_stats) = patched.map(|stale| stale || restored) {
                let mut d = lock(&dirty_arc);
                if d.epoch() == seen_epoch {
                    let exit_epoch = d.mark_full();
                    drop(d);
                    cached.epoch = exit_epoch;
                    cached.key = key_after.clone();
                    cached.stale_stats |= has_stale_stats;
                    *lock(&slot.status) = Some(cached);
                    invalidate.disarm();
                    if has_stale_stats {
                        refresh_stats = Some((open.clone(), dirty_arc, exit_epoch, key_after));
                    }
                }
            }
        }
        drop(invalidate);
        drop(_paused);
        drop(one_writer);
        if let Some((open, dirty_arc, exit_epoch, key_after)) = refresh_stats {
            self.maybe_refresh_index_stats(&open, dirty_arc, exit_epoch, key_after);
        }
        Ok(value)
    }
}

/// Makes a status read before HEAD moved say what's staged against the new HEAD.
fn follow_head(repo: &Repo, status: &mut Status) -> Result<(), Error> {
    status.head = repo.head()?;
    repo.restage_entries(&mut status.entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::JobState;
    use crate::oplog::label_paths;
    use crate::testing::TestRepo;

    #[test]
    fn an_open_and_every_write_answer_with_the_state_they_leave() {
        let session = Session::default();
        let repo = TestRepo::init();
        repo.write("a.txt", "a\n").commit_all("init");
        repo.write("b.txt", "b\n");
        let opened = session.open(repo.path()).unwrap();
        let first = opened.state.unwrap();
        assert_eq!(first.status.entries.len(), 1);
        assert_eq!(first.undo, None);

        let paths = ["b.txt".to_owned()];
        let staged = session.stage(opened.id, &paths).unwrap().state.unwrap();
        assert!(staged.read > first.read);
        assert_eq!(staged.undo, Some(label_paths("Stage", &paths)));
        let now = session.repo_state(opened.id).unwrap();
        assert!(now.read > staged.read);
        assert_eq!(now.status, staged.status);
    }

    #[test]
    fn a_write_that_leaves_a_file_s_times_out_of_date_in_the_index_updates_them() {
        let session = Session::default();
        let repo = TestRepo::init();
        repo.write("a.txt", "a\n").commit_all("init");
        let id = session.open_watched(repo.path(), |_| {}).unwrap().id;
        let until = Instant::now() + std::time::Duration::from_secs(10);
        let wait = |what: &str, done: &dyn Fn() -> bool| {
            while !done() {
                assert!(Instant::now() < until, "{what}");
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        };
        wait("the status is never kept", &|| {
            session.repo_status(id).unwrap();
            let kept = lock(&session.get(id).unwrap().slot.status)
                .as_ref()
                .is_some_and(|c| !c.stale_stats);
            kept && lock(&session.index_stat_refreshes).is_empty()
        });

        session
            .exclusive_job(id, "Stage by content", false, |_, _| {
                let blob = repo.git(&["rev-parse", "HEAD:a.txt"]);
                let entry = format!("100644,{},a.txt", blob.trim());
                repo.git(&["update-index", "--cacheinfo", &entry]);
                assert!(!repo.git(&["diff-files", "--name-only"]).is_empty());
                Ok(((), Touched::Paths(vec!["a.txt".into()])))
            })
            .unwrap();
        wait("the index keeps the old times", &|| {
            repo.git(&["diff-files", "--name-only"]).is_empty()
        });
    }

    #[test]
    fn a_refresh_says_whether_refs_or_config_moved() {
        let session = Session::default();
        let repo = TestRepo::init();
        repo.write("a.txt", "a\n").commit_all("init");
        let id = session.open(repo.path()).unwrap().id;

        repo.write("a.txt", "edited\n");
        assert!(!session.refresh(id).unwrap().refs_moved, "a file edit");
        repo.git(&["branch", "side"]);
        assert!(session.refresh(id).unwrap().refs_moved, "a new branch");
        assert!(!session.refresh(id).unwrap().refs_moved, "nothing since");
        repo.git(&["config", "branch.main.description", "notes"]);
        assert!(session.refresh(id).unwrap().refs_moved, "the config");
    }

    #[test]
    fn every_write_is_a_job_named_after_its_action_with_git_in_its_log() {
        let session = Session::default();
        let repo = TestRepo::init();
        repo.write("a.txt", "a\n").commit_all("init");
        let id = session.open(repo.path()).unwrap().id;
        repo.write("b.txt", "b\n");
        session.stage(id, &["b.txt".to_owned()]).unwrap();
        let job = session
            .jobs
            .list()
            .into_iter()
            .find(|j| j.kind == JobKind::Write)
            .expect("a write job");
        assert_eq!(job.title, label_paths("Stage", &["b.txt".to_owned()]));
        assert_eq!(
            (job.state, job.repo, job.cancellable),
            (JobState::Done, Some(id), false)
        );
        let log = session.jobs.detail(job.id).unwrap().log;
        assert!(
            log.iter()
                .any(|l| l.kind == jobs::LogKind::Command && l.text.starts_with("git ")),
            "{log:?}"
        );
    }

    #[test]
    fn closing_can_wait_for_the_write_under_way() {
        let session = Session::default();
        let repo = TestRepo::init();
        repo.write("a.txt", "a\n").commit_all("init");
        let id = session.open(repo.path()).unwrap().id;
        assert!(!session.writing());
        let ended = std::sync::atomic::AtomicBool::new(false);
        let (started, wait) = std::sync::mpsc::channel();
        std::thread::scope(|s| {
            s.spawn(|| {
                session
                    .write(id, "slow", |_, _| {
                        started.send(()).unwrap();
                        std::thread::sleep(std::time::Duration::from_millis(200));
                        ended.store(true, std::sync::atomic::Ordering::SeqCst);
                        Ok(())
                    })
                    .unwrap();
            });
            wait.recv().unwrap();
            assert!(session.writing());
            session.wait_for_writes();
            assert!(ended.load(std::sync::atomic::Ordering::SeqCst));
        });
    }

    #[test]
    fn a_rebase_s_own_words_are_in_its_job_s_log() {
        let session = Session::default();
        let repo = TestRepo::init();
        repo.write("a.txt", "a\n").commit_all("init");
        repo.git(&["checkout", "-q", "-b", "side"]);
        repo.write("side.txt", "side\n").commit_all("side");
        repo.git(&["checkout", "-q", "main"]);
        repo.write("a.txt", "b\n").commit_all("main moves");
        repo.git(&["checkout", "-q", "side"]);
        let id = session.open(repo.path()).unwrap().id;
        session.rebase(id, "main").unwrap();
        let said = session.jobs.list().iter().any(|j| {
            let log = session.jobs.detail(j.id).unwrap().log;
            log.iter()
                .any(|l| l.kind == jobs::LogKind::Out && l.text.contains("Successfully rebased"))
        });
        assert!(said);
    }
}
