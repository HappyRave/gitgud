use super::keeper::Wake;
use super::tasks::Slot;
use super::{OpenRepo, Session, lock};
use crate::image::Version;
use crate::jobs::{JobKind, JobSpec};
use crate::lfs::{self, LfsCacheStats, LfsInfo, LfsLock};
use crate::oplog::OpLog;
use crate::partial_lfs::{self, FollowCheck, Followed, LfsPlan, PartialState};
use crate::repo::{Error, Repo, read_err};
use crate::task::Cancel;

impl Session {
    /// Git LFS info and host lock support (Bitbucket Cloud disables locks).
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or [`Error::Command`].
    pub fn lfs_info(&self, id: u32) -> Result<LfsInfo, Error> {
        let open = self.get(id)?;
        lfs::lfs_info(&*self.git()?, &open.repo)
    }

    /// Lists Git LFS locks on the remote.
    ///
    /// # Errors
    /// See [`lfs::lfs_locks_list`].
    pub fn lfs_locks(&self, id: u32) -> Result<Vec<LfsLock>, Error> {
        let open = self.get(id)?;
        lfs::lfs_locks_list(&*self.git()?, &open.repo)
    }

    /// Locks `path` with `git lfs lock`.
    ///
    /// # Errors
    /// See [`lfs::lfs_lock`].
    pub fn lfs_lock(&self, id: u32, path: &str) -> Result<(), Error> {
        let open = self.get(id)?;
        lfs::lfs_lock(&*self.git()?, &open.repo, path)?;
        open.slot.wake(Wake::Locks);
        Ok(())
    }

    /// Unlocks `path` with `git lfs unlock`.
    ///
    /// # Errors
    /// See [`lfs::lfs_unlock`].
    pub fn lfs_unlock(&self, id: u32, path: &str, force: bool) -> Result<(), Error> {
        let open = self.get(id)?;
        lfs::lfs_unlock(&*self.git()?, &open.repo, path, force)?;
        open.slot.wake(Wake::Locks);
        Ok(())
    }

    /// Lists active locks held by us on files touched in commits about to be pushed.
    ///
    /// # Errors
    /// See [`lfs::locks_in_push`].
    pub fn lfs_locks_in_push(
        &self,
        id: u32,
        remote: &str,
        remote_branch: &str,
        branch: &str,
    ) -> Result<Vec<LfsLock>, Error> {
        let open = self.get(id)?;
        lfs::locks_in_push(&*self.git()?, &open.repo, remote, remote_branch, branch)
    }

    /// Quietly downloads the LFS objects the current branch's upstream needs when
    /// the branch is behind it, so a pull later doesn't wait for them. Gives way to
    /// a fetch, pull or push the user starts, like the background fetch.
    /// Returns `Ok(true)` when it downloaded, `Ok(false)` when skipped.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] if closed; git-lfs's error (no network, a missing
    /// object on the server...).
    pub fn prefetch_upstream_lfs(&self, id: u32) -> Result<bool, Error> {
        let open = self.get(id)?;
        let git = &self.git()?;
        let Ok(target) = open.repo.pull_target() else {
            return Ok(false);
        };
        let Some(remote) = &target.remote else {
            return Ok(false);
        };
        if open.repo.upstream_counts(&target.upstream_full)?.1 == 0 {
            return Ok(false);
        }
        let Ok((_slot, cancel)) = self.start_task(id, Slot::Background) else {
            return Ok(false);
        };
        let spec = JobSpec::new(JobKind::Lfs, "LFS prefetch")
            .background()
            .cancel(cancel.clone());
        let res = self.as_job(self.repo_job(id, spec)?, |job| {
            job.start();
            open.repo.fetch_lfs_for_pull(
                git,
                remote,
                &target.upstream_full,
                true,
                &mut |p| job.progress(&p),
                &cancel,
            )
        });
        match res {
            Err(Error::Cancelled) => Ok(false),
            other => other.map(|()| true),
        }
    }

    /// Measures local Git LFS cache footprint and dry-run prunable objects in repo `id`.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Read`], or [`Error::Command`].
    pub fn lfs_cache_stats(&self, id: u32) -> Result<LfsCacheStats, Error> {
        let repo = &self.get(id)?.repo;
        let undoable = OpLog::for_repo(repo).lfs_oids(repo)?;
        lfs::lfs_cache_stats(&*self.git()?, repo, &undoable)
    }

    /// What partial download `state` (else the saved one, else the build's scenes) would
    /// download in repo `id` (R10-B). Downloads the LFS-stored scenes and prefabs it has
    /// to read, into `.git/lfs` only.
    ///
    /// A newer plan for the same repo cancels this one, killing a download it runs.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Cancelled`] when a newer plan took over, or
    /// git-lfs's error.
    pub fn lfs_partial_plan(&self, id: u32, state: Option<PartialState>) -> Result<LfsPlan, Error> {
        let open = self.get(id)?;
        let worktree = self.worktree_paths(&open)?;
        self.lfs_plan_job(id, state, worktree, false)
    }

    /// The working copy's changed paths, from the cached status when it is current.
    fn worktree_paths(&self, open: &OpenRepo) -> Result<Vec<String>, Error> {
        Ok(self
            .read_status_cached(open, &open.repo)?
            .entries
            .into_iter()
            .map(|e| e.path)
            .collect())
    }

    fn lfs_plan_job(
        &self,
        id: u32,
        state: Option<PartialState>,
        worktree: Vec<String>,
        background: bool,
    ) -> Result<LfsPlan, Error> {
        let OpenRepo { repo, slot, .. } = self.get(id)?;
        let state = match state {
            Some(s) => s,
            None => partial_lfs::load_state(&repo)?.unwrap_or_else(PartialState::build),
        };
        let git = self.git()?;
        let mut spec = self.repo_job(id, JobSpec::new(JobKind::Lfs, "Plan LFS downloads"))?;
        spec.background = background;
        self.as_job(spec, |job| {
            job.start();
            let cancel = job.cancel_token();
            if background {
                slot.follow_plan.start(cancel);
            } else {
                slot.lfs_plan.start(cancel);
            }
            Ok(partial_lfs::plan_with(&git, &repo, &state, worktree, cancel)?.0)
        })
    }

    /// Makes repo `id` partial with `state`, or whole again with `None`: downloads what it
    /// needs and turns unneeded unmodified files back into pointers. Not in the op log:
    /// every file it touches can be downloaded again.
    ///
    /// # Errors
    /// [`Error::Refused`] while Unity is open and files would turn into pointers, or while
    /// another remote operation runs; [`Error::Cancelled`]; git's error.
    pub fn lfs_partial_apply(
        &self,
        id: u32,
        state: Option<PartialState>,
    ) -> Result<LfsPlan, Error> {
        let title = if state.is_some() {
            "Apply LFS downloads"
        } else {
            "Download every LFS file"
        };
        let plan = self.run_task(id, JobSpec::new(JobKind::Lfs, title), |job, cancel| {
            partial_lfs::apply(
                &*self.git()?,
                &self.get(id)?.repo,
                state.as_ref(),
                &|step| self.exclusive(id, title, |_, _| step()),
                &mut |p| job.progress(&p),
                cancel,
            )
        })?;
        lock(&self.get(id)?.slot.lfs_follow).take();
        self.refresh(id)?;
        Ok(plan)
    }

    /// Saves `state` for partial repo `id` (`None`: the saved one, adopting your edits) and
    /// downloads what it wants that isn't here; only adds, so it runs with Unity open.
    /// Above `limit` bytes it downloads nothing and says what waits.
    ///
    /// # Errors
    /// [`Error::Refused`] while another remote operation runs; [`Error::Cancelled`]; git's error.
    pub fn lfs_partial_update(
        &self,
        id: u32,
        state: Option<PartialState>,
        limit: Option<u64>,
    ) -> Result<Followed, Error> {
        let title = "Download LFS files for your scenes";
        let followed = self.run_task(id, JobSpec::new(JobKind::Lfs, title), |job, cancel| {
            partial_lfs::update(
                &*self.git()?,
                &self.get(id)?.repo,
                state.as_ref(),
                limit,
                &|step| self.exclusive(id, title, |_, _| step()),
                &mut |p| job.progress(&p),
                cancel,
            )
        })?;
        lock(&self.get(id)?.slot.lfs_follow).take();
        self.refresh(id)?;
        Ok(followed)
    }

    /// Follows `scene` too, and downloads what it uses that isn't here.
    ///
    /// # Errors
    /// As [`Session::lfs_partial_update`].
    pub fn lfs_follow_scene(&self, id: u32, scene: &str) -> Result<Followed, Error> {
        let mut state =
            partial_lfs::load_state(&self.get(id)?.repo)?.unwrap_or_else(PartialState::build);
        state.follow(scene);
        self.lfs_partial_update(id, Some(state), None)
    }

    /// What following repo `id`'s scenes would download now, and the unfollowed scenes
    /// Unity has open (R17-B1, B2, B4). Plans only when HEAD, your edits, the open scenes
    /// or the saved state changed since the last check; adopts your edits into the state.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`]; as [`Session::lfs_partial_plan`].
    pub fn lfs_follow_check(&self, id: u32) -> Result<FollowCheck, Error> {
        let open = self.get(id)?;
        let OpenRepo { repo, slot, .. } = &open;
        let Some(state) = partial_lfs::load_state(repo)? else {
            return Ok(FollowCheck {
                ask_above: partial_lfs::ask_above(),
                ..FollowCheck::default()
            });
        };
        let git = self.git()?;
        let worktree = self.worktree_paths(&open)?;
        let key = partial_lfs::follow_key(&git, repo, worktree.clone())?;
        if let Some((k, check)) = &*lock(&slot.lfs_follow)
            && *k == key
        {
            return Ok(check.clone());
        }
        let plan = self.lfs_plan_job(id, Some(state), worktree.clone(), true)?;
        let check = FollowCheck::of(&plan);
        let key = self.exclusive_background_no_files(id, "Follow LFS scenes", |open, git| {
            let changed = if let Some(mut disk_state) = partial_lfs::load_state(&open.repo)?
                && partial_lfs::adopt(&mut disk_state, &plan)
            {
                partial_lfs::save(&open.repo, &disk_state)?;
                true
            } else {
                false
            };
            if changed {
                partial_lfs::follow_key(git, &open.repo, worktree.clone())
            } else {
                Ok(key.clone())
            }
        })?;
        *lock(&slot.lfs_follow) = Some((key, check.clone()));
        Ok(check)
    }

    /// Persists newly seen pack paths for partial repo `id` without re-planning.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`] or disk read/write errors.
    pub fn lfs_partial_save_seen(&self, id: u32, seen: &[String]) -> Result<(), Error> {
        let changed = self.exclusive_no_files(id, "Mark packs seen", |open, _| {
            partial_lfs::save_seen(&open.repo, seen)
        })?;
        if changed {
            lock(&self.get(id)?.slot.lfs_follow).take();
        }
        Ok(())
    }

    /// Prunes unreferenced local Git LFS objects in repo `id`, but none an undo still needs,
    /// and returns updated cache stats.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Read`] or [`Error::Command`].
    pub fn lfs_prune(&self, id: u32) -> Result<LfsCacheStats, Error> {
        self.exclusive_no_files(id, "Prune the LFS cache", |open, git| {
            let undoable = OpLog::for_repo(&open.repo).lfs_oids(&open.repo)?;
            lfs::lfs_prune(git, &open.repo, &undoable)
        })
    }

    /// Downloads one unhydrated LFS object (`oid`) under the repo's cancellable task slot.
    /// Requests for the same object take turns.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Refused`], [`Error::Cancelled`], or [`Error::Command`].
    pub fn lfs_fetch_object(
        &self,
        id: u32,
        oid: &str,
        size: u64,
        path: Option<&str>,
    ) -> Result<bool, Error> {
        let open = self.get(id)?;
        let trimmed = oid.trim();
        let normalized = trimmed.to_ascii_lowercase();
        let git = &self.git()?;
        let gate = open.slot.fetch_gate(&normalized);
        let _one_at_a_time = gate.wait();
        if lfs::lfs_is_hydrated(&open.repo, &normalized) {
            return Ok(false);
        }
        let spec = JobSpec::new(
            JobKind::Lfs,
            path.map_or_else(
                || "Download an LFS file".to_owned(),
                |p| format!("Download {p}"),
            ),
        );
        self.run_task(id, spec, |job, cancel| {
            lfs::lfs_fetch_object_with_progress(
                git,
                &open.repo,
                trimmed,
                size,
                path,
                &mut |p| job.progress(&p),
                cancel,
            )
        })
    }

    /// Downloads the LFS object `stored` (file `path` as git stores it) points to, when it
    /// is a pointer to an object up to the auto-fetch limit that isn't here yet.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], or [`Error::Command`] with git-lfs's message.
    pub(super) fn fetch_pointed(
        &self,
        id: u32,
        repo: &Repo,
        path: &str,
        stored: &[u8],
    ) -> Result<(), Error> {
        if let Some((oid, size)) = lfs::parse_lfs_pointer(stored)
            && size <= lfs::AUTO_FETCH_MAX_BYTES
            && !lfs::lfs_is_hydrated(repo, &oid)
            && repo.primary_remote_url().is_some()
        {
            let open = self.get(id)?;
            let gate = open.slot.fetch_gate(&oid.to_ascii_lowercase());
            let _one_at_a_time = gate.wait();
            lfs::lfs_fetch_object(&*self.git()?, repo, &oid, size, Some(path))?;
        }
        Ok(())
    }

    /// `stored` (file `path` as git stores it) with its LFS object in place, downloaded
    /// first when it is up to the auto-fetch limit and `fetch` allows.
    ///
    /// # Errors
    /// As [`Session::fetch_pointed`]; [`Error::NotDownloaded`] when the object isn't here
    /// after that.
    pub(super) fn resolve_stored(
        &self,
        id: u32,
        repo: &Repo,
        path: &str,
        stored: Vec<u8>,
        fetch: bool,
    ) -> Result<Vec<u8>, Error> {
        if fetch {
            self.fetch_pointed(id, repo, path, &stored)?;
        }
        repo.lfs_resolve_with_fetch(None, path, stored, lfs::AUTO_FETCH_MAX_BYTES)
    }

    /// What [`Session::prefetch_scene_lfs`] runs, and how many objects it asked for.
    ///
    /// # Errors
    /// [`Error::UnknownRepo`], [`Error::Read`] when `version` doesn't resolve to a
    /// commit, or [`Error::Command`] with git-lfs's message.
    #[cfg(any(test, feature = "test-util"))]
    pub fn fetch_lfs_objects(
        &self,
        id: u32,
        version: &Version,
        paths: &[String],
    ) -> Result<usize, Error> {
        fetch_lfs_batch(
            &*self.git()?,
            &self.get(id)?,
            version,
            paths,
            &Cancel::default(),
        )
    }

    /// Downloads in the background, together, the LFS objects of a scene or prefab the 3D
    /// view is about to stream: its materials' maps and its model files.
    pub(super) fn prefetch_scene_lfs(
        &self,
        id: u32,
        version: &Version,
        info: &crate::model::ModelInfo,
    ) {
        let (Ok(git), Ok(open)) = (self.git(), self.get(id)) else {
            return;
        };
        let mut paths: Vec<String> = info.models.keys().cloned().collect();
        for m in info
            .materials
            .iter()
            .chain(info.models.values().flat_map(|m| &m.materials))
        {
            paths.extend(m.base_map.iter().chain(&m.normal_map).cloned());
        }
        let version = version.clone();
        let cancel = Cancel::default();
        open.slot.scene_lfs.start(&version, &cancel);
        std::thread::spawn(move || {
            if let Err(e) = fetch_lfs_batch(&git, &open, &version, &paths, &cancel)
                && !matches!(e, Error::Cancelled)
            {
                eprintln!("gitgud: the scene's LFS files couldn't be downloaded together: {e}");
            }
        });
    }
}

/// Downloads in one git-lfs run (one per command line's worth) the LFS objects up to
/// the auto-fetch limit that `paths` point to at `version` and that aren't here, so
/// a scene's textures and models don't take a git-lfs process each. Their fetch
/// gates are held meanwhile: a request for one of them waits for this run instead of
/// starting its own. Returns how many objects it asked for.
fn fetch_lfs_batch(
    git: &crate::cli::GitCli,
    open: &OpenRepo,
    version: &Version,
    paths: &[String],
    cancel: &Cancel,
) -> Result<usize, Error> {
    if cancel.is_cancelled() {
        return Ok(0);
    }
    let repo = &open.repo;
    let Some(remote) = repo.primary_remote() else {
        return Ok(0);
    };
    let commit = match version {
        Version::Commit(c) => c.clone(),
        Version::Parent(c) => format!("{c}^"),
        _ => "HEAD".to_owned(),
    };
    let commit = repo
        .gix()
        .rev_parse_single(commit.as_str())
        .map_err(read_err)?
        .to_string();
    if !repo.uses_lfs_at(&commit)? {
        return Ok(0);
    }
    // The index's pointer stands in for the work tree's file, which may be gigabytes.
    let at = if *version == Version::Worktree {
        &Version::Index
    } else {
        version
    };
    let mut wanted: Vec<(String, &String)> = paths
        .iter()
        .filter_map(|p| {
            let (oid, size) = lfs::parse_lfs_pointer(&repo.file_at(p, at).ok()?)?;
            let oid = oid.to_ascii_lowercase();
            (size <= lfs::AUTO_FETCH_MAX_BYTES && !lfs::lfs_is_hydrated(repo, &oid))
                .then_some((oid, p))
        })
        .collect();
    // Gates taken in one order, so two runs can't each hold what the other waits for.
    wanted.sort_unstable();
    wanted.dedup_by(|a, b| a.0 == b.0);
    let gates: Vec<_> = wanted
        .iter()
        .map(|(oid, _)| open.slot.fetch_gate(oid))
        .collect();
    let _held: Vec<_> = gates.iter().map(|g| g.wait()).collect();
    if cancel.is_cancelled() {
        return Ok(0);
    }
    let missing: Vec<String> = wanted
        .iter()
        .filter(|(oid, _)| !lfs::lfs_is_hydrated(repo, oid))
        .map(|(_, p)| (*p).clone())
        .collect();
    if missing.is_empty() {
        return Ok(0);
    }
    partial_lfs::fetch_objects(git, repo, &missing, Some((&remote, &commit)), cancel)?;
    Ok(missing.len())
}
