mod edits;
mod include;
mod listing;
mod patterns;
mod plan;
mod project;
mod state;
mod walk;

use std::collections::{BTreeSet, HashSet};
use std::path::Path;

use serde::Serialize;

use crate::cli::GitCli;
use crate::lfs::{lfs_is_hydrated, parse_lfs_pointer};
use crate::paths::read_present;
use crate::repo::{Error, Repo, read_err};
use crate::task::{Cancel, Progress};
use edits::edited_paths;
use include::{include_config_path, set_fetchinclude, write_include_config};
use listing::{LfsFile, lfs_files};
use patterns::{include_patterns, pattern, pattern_chunks};
use plan::under;
pub use plan::{Level, LfsPlan, Pack, Part, Parts, PlanFile, SceneShare, Share, plan, plan_with};
use project::{open_scenes_file, unity_open};
pub use state::{PartialState, load_state, save, save_seen};
use state::{STATE_FILE, sanitize_state, save_state};

/// What [`update`] did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Followed {
    pub downloaded: Share,
    /// Wanted but left for the user to confirm: above the limit.
    pub waiting: Share,
    /// Packs new since the dialog last showed them.
    pub new_packs: Vec<String>,
    /// `None` for a repo that isn't partial.
    pub plan: Option<LfsPlan>,
}

/// What a partial repo's follow would do now, for the frontend to run or ask about.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FollowCheck {
    pub partial: bool,
    /// What the followed scenes use that isn't downloaded yet.
    pub to_download: Share,
    /// Scenes open in Unity that aren't followed, with what following them brings (R17-B4).
    pub offers: Vec<SceneShare>,
    /// Automatic downloads above this many bytes ask first ([`ask_above`]).
    pub ask_above: u64,
}

impl FollowCheck {
    #[must_use]
    pub fn of(plan: &LfsPlan) -> Self {
        Self {
            partial: plan.partial,
            to_download: plan.to_download,
            offers: plan
                .scenes
                .iter()
                .filter(|s| s.open && !s.on)
                .cloned()
                .collect(),
            ask_above: ask_above(),
        }
    }
}

const ASK_ABOVE: u64 = 500 << 20;

/// Automatic downloads above this ask first (R17-B6): 500 MiB, or in debug builds
/// `GITGUD_LFS_ASK_ABOVE` (bytes), so e2e tests can reach the limit with small files.
#[must_use]
pub fn ask_above() -> u64 {
    crate::debug_env("GITGUD_LFS_ASK_ABOVE").unwrap_or(ASK_ABOVE)
}

/// Downloads the LFS objects of `paths` into the local store, without touching the work
/// tree: as HEAD has them, or as commit `at` (remote, commit id) does.
pub fn fetch_objects(
    git: &GitCli,
    repo: &Repo,
    paths: &[String],
    at: Option<(&str, &str)>,
    cancel: &Cancel,
) -> Result<(), Error> {
    for chunk in pattern_chunks(paths.iter().map(|p| pattern(p))) {
        let mut args = vec!["lfs", "fetch", "--include", &chunk, "--exclude", ""];
        if let Some((remote, commit)) = at {
            args.extend([remote, commit]);
        }
        git.run_with_progress(repo.root(), &args, &mut |_| {}, cancel)?;
    }
    Ok(())
}

/// Points git-lfs at `wanted`.
fn want(git: &GitCli, repo: &Repo, plan: &LfsPlan, wanted: &BTreeSet<String>) -> Result<(), Error> {
    let names: Vec<String> = plan.files.iter().map(|f| f.path.clone()).collect();
    let include = include_patterns(wanted, &names).join(",");
    // An empty include list would mean "everything" to git-lfs.
    let value = if include.is_empty() {
        "gitgud-nothing-wanted"
    } else {
        &include
    };
    set_fetchinclude(git, repo, Some(value))
}

/// Runs a step that writes the repo, alone: with its write lock held where there is one.
/// Downloads run outside of it, so staging and committing go on meanwhile.
pub type Alone<'a> = &'a dyn Fn(&mut dyn FnMut() -> Result<(), Error>) -> Result<(), Error>;

/// Downloads the LFS files git-lfs wants, then, `alone`, puts them in the work tree and runs
/// `finish`. Starts over when HEAD moved meanwhile. `wanted` limits what counts as arrived
/// when the download fails.
fn download(
    git: &GitCli,
    repo: &Repo,
    wanted: Option<&BTreeSet<String>>,
    alone: Alone,
    finish: &dyn Fn() -> Result<(), Error>,
    on_progress: &mut dyn FnMut(Progress),
    cancel: &Cancel,
) -> Result<(), Error> {
    let head = || repo.gix().head_id().ok().map(gix::Id::detach);
    loop {
        let fetched = head();
        if let Err(err) = git.run_with_progress(repo.root(), &["lfs", "fetch"], on_progress, cancel)
        {
            let arrived = |f: &LfsFile| {
                !f.checkout
                    && wanted.is_none_or(|w| w.contains(&f.name))
                    && lfs_is_hydrated(repo, &f.oid)
            };
            // A file the server lost: the pull puts the others in place and names it.
            if matches!(err, Error::Cancelled) || !lfs_files(git, repo)?.iter().any(arrived) {
                return Err(err);
            }
        }
        let mut moved = false;
        alone(&mut || {
            moved = head() != fetched;
            if moved {
                return Ok(());
            }
            git.run_with_progress(repo.root(), &["lfs", "pull"], on_progress, cancel)?;
            finish()
        })?;
        if !moved {
            return Ok(());
        }
    }
}

/// Saves `state`, points git-lfs at what it downloads, downloads it, and turns files it no
/// longer needs back into pointers where that loses nothing (unmodified, object kept in
/// `.git/lfs`). `None` makes the repo whole again: every LFS file downloaded.
///
/// # Errors
/// [`Error::Refused`] while Unity has the project open and files would turn into pointers;
/// [`Error::Cancelled`]; git's error.
pub fn apply(
    git: &GitCli,
    repo: &Repo,
    state: Option<&PartialState>,
    alone: Alone,
    on_progress: &mut dyn FnMut(Progress),
    cancel: &Cancel,
) -> Result<LfsPlan, Error> {
    let Some(raw_state) = state else {
        alone(&mut || {
            set_fetchinclude(git, repo, None)?;
            save_state(repo, None)
        })?;
        download(git, repo, None, alone, &|| Ok(()), on_progress, cancel)?;
        return Ok(plan(git, repo, &PartialState::build(), cancel)?.0);
    };
    let clean_state = sanitize_state(raw_state)?;
    let (planned, wanted) = plan(git, repo, &clean_state, cancel)?;
    if planned.files.is_empty() {
        // Nothing in LFS: nothing to choose, and no config to leave behind.
        return Ok(planned);
    }
    let planned_head = repo.gix().head_id().ok().map(gix::Id::detach);
    let dehydrate: Vec<PlanFile> = planned
        .files
        .iter()
        .filter(|f| f.on_disk && f.part == Part::Cloud)
        .cloned()
        .collect();
    let ensure_unity_closed = |list: &[PlanFile]| {
        if !list.is_empty() && unity_open(repo) {
            return Err(Error::Refused(format!(
                "close Unity first: {} downloaded files would turn back into pointers under it",
                list.len()
            )));
        }
        Ok(())
    };
    ensure_unity_closed(&dehydrate)?;
    let prev_state = load_state(repo)?;
    let prev_include = read_present(&include_config_path(repo))?;
    alone(&mut || {
        save_state(repo, Some(&clean_state))?;
        want(git, repo, &planned, &wanted)
    })?;
    let free = || {
        let current_head = repo.gix().head_id().ok().map(gix::Id::detach);
        if current_head != planned_head {
            let (fresh, _) = plan(git, repo, &clean_state, cancel)?;
            let fresh_dehydrate: Vec<PlanFile> = fresh
                .files
                .iter()
                .filter(|f| f.on_disk && f.part == Part::Cloud)
                .cloned()
                .collect();
            ensure_unity_closed(&fresh_dehydrate)?;
            let refs: Vec<&PlanFile> = fresh_dehydrate.iter().collect();
            return to_pointers(git, repo, &refs);
        }
        ensure_unity_closed(&dehydrate)?;
        let refs: Vec<&PlanFile> = dehydrate.iter().collect();
        to_pointers(git, repo, &refs)
    };
    if let Err(err) = download(git, repo, Some(&wanted), alone, &free, on_progress, cancel) {
        let restored = alone(&mut || {
            save_state(repo, prev_state.as_ref())?;
            match &prev_include {
                Some(body) => write_include_config(git, repo, body),
                None => set_fetchinclude(git, repo, None),
            }
        });
        if let Err(e) = restored {
            eprintln!("gitgud: can't put the previous partial LFS choice back: {e}");
        }
        return Err(err);
    }
    Ok(plan(git, repo, &clean_state, cancel)?.0)
}

/// Adds the scenes, prefabs and LFS files you changed to `state` for good, so they stay
/// followed and kept once pushed (R17-B2, B3). Returns whether `state` changed.
pub fn adopt(state: &mut PartialState, plan: &LfsPlan) -> bool {
    let before = state.clone();
    for s in &plan.scenes {
        if s.edited && !s.build && !state.scenes.contains(&s.path) {
            state.scenes.push(s.path.clone());
        }
    }
    for f in &plan.files {
        if f.edited && !state.kept.iter().any(|k| under(&f.path, k)) {
            state.kept.push(f.path.clone());
        }
    }
    *state != before
}

/// Saves `state` (`None`: keeps the saved one, adopting your edits into it) and downloads
/// what it wants that isn't here yet. Only adds: nothing turns back into a pointer, so it
/// runs with Unity open (R17-B5). Above `limit` bytes it downloads nothing and says what
/// waits (R17-B6). A whole repo is left alone.
///
/// # Errors
/// [`Error::Cancelled`]; git's or git-lfs's error.
pub fn update(
    git: &GitCli,
    repo: &Repo,
    state: Option<&PartialState>,
    limit: Option<u64>,
    alone: Alone,
    on_progress: &mut dyn FnMut(Progress),
    cancel: &Cancel,
) -> Result<Followed, Error> {
    let none = Followed {
        downloaded: Share::default(),
        waiting: Share::default(),
        new_packs: Vec::new(),
        plan: None,
    };
    let (mut state, chosen) = match state {
        Some(s) => (sanitize_state(s)?, true),
        None => match load_state(repo)? {
            Some(s) => (sanitize_state(&s)?, false),
            None => return Ok(none),
        },
    };
    on_progress(Progress::step("Checking what your scenes use"));
    let (mut planned, wanted) = plan(git, repo, &state, cancel)?;
    if (chosen | adopt(&mut state, &planned)) && !planned.files.is_empty() {
        alone(&mut || {
            // Packs marked seen during the plan stay so.
            for pack in load_state(repo)?.into_iter().flat_map(|s| s.seen) {
                if !state.seen.contains(&pack) {
                    state.seen.push(pack);
                }
            }
            save_state(repo, Some(&state))
        })?;
        planned.state = state;
        planned.partial = true;
    }
    let waiting = planned.to_download;
    let none = Followed {
        new_packs: planned
            .packs
            .iter()
            .filter(|p| p.new)
            .map(|p| p.path.clone())
            .collect(),
        ..none
    };
    if limit.is_some_and(|l| waiting.bytes > l) {
        return Ok(Followed {
            waiting,
            plan: Some(planned),
            ..none
        });
    }
    if planned.files.is_empty() {
        return Ok(Followed {
            plan: Some(planned),
            ..none
        });
    }
    alone(&mut || want(git, repo, &planned, &wanted))?;
    let mut downloaded = Share::default();
    if waiting.files > 0 {
        download(
            git,
            repo,
            Some(&wanted),
            alone,
            &|| Ok(()),
            on_progress,
            cancel,
        )?;
        let here: HashSet<String> = lfs_files(git, repo)?
            .into_iter()
            .filter(|f| f.checkout)
            .map(|f| f.name)
            .collect();
        for f in &mut planned.files {
            if f.part != Part::Cloud && !f.on_disk {
                let now_here = here.contains(&f.path) || f.edited;
                if now_here {
                    downloaded.add(f.bytes);
                }
                f.on_disk = now_here;
            }
        }
        planned.tally();
    }
    Ok(Followed {
        downloaded,
        plan: Some(planned),
        ..none
    })
}

/// What decides [`update`]'s plan besides the saved state: HEAD, your edits, and the
/// scenes open in Unity. Cheap next to a plan, so a caller can skip planning when it is
/// unchanged. `worktree` is the working copy's changed paths.
///
/// # Errors
/// Git's error reading the log.
pub fn follow_key(git: &GitCli, repo: &Repo, worktree: Vec<String>) -> Result<String, Error> {
    let stamp = |p: &Path| {
        std::fs::metadata(p)
            .and_then(|m| m.modified())
            .map(|t| format!("{t:?}"))
            .unwrap_or_default()
    };
    let mut key = repo
        .gix()
        .head_id()
        .map(|id| id.to_string())
        .unwrap_or_default();
    key.push('|');
    key.push_str(&stamp(&repo.git_dir().join(STATE_FILE)));
    if let Some(file) = open_scenes_file(repo) {
        key.push('|');
        key.push_str(&stamp(&file));
    }
    for path in edited_paths(git, repo, worktree)? {
        key.push('|');
        key.push_str(&path);
        key.push('@');
        key.push_str(&stamp(&repo.root().join(&path)));
    }
    Ok(key)
}

/// Writes `bytes` over `file`; a read-only one (an LFS file nobody locked) stays read-only.
fn overwrite(file: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let perms = std::fs::metadata(file)?.permissions();
    if !perms.readonly() {
        return std::fs::write(file, bytes);
    }
    let mut writable = perms.clone();
    #[allow(clippy::permissions_set_readonly_false)]
    writable.set_readonly(false);
    std::fs::set_permissions(file, writable)?;
    let written = std::fs::write(file, bytes);
    std::fs::set_permissions(file, perms)?;
    written
}

/// Writes the pointer back over each of `files` whose object is in the store and that
/// has no change, staged or not, then refreshes their index entries (same blob). One that
/// can't be written stays downloaded, logged.
fn to_pointers(git: &GitCli, repo: &Repo, files: &[&PlanFile]) -> Result<(), Error> {
    if files.is_empty() {
        return Ok(());
    }
    let changed: BTreeSet<String> = repo.status()?.entries.into_iter().map(|e| e.path).collect();
    let gix = repo.gix();
    let index = repo.cached_index()?;
    let mut done = Vec::new();
    for f in files {
        if changed.contains(&f.path) {
            continue;
        }
        let Some(entry) = index.entry_by_path(f.path.as_str().into()) else {
            continue;
        };
        let pointer = gix.find_blob(entry.id).map_err(read_err)?.take_data();
        let Some((oid, _)) = parse_lfs_pointer(&pointer) else {
            continue;
        };
        if !lfs_is_hydrated(repo, &oid) {
            continue;
        }
        match overwrite(&repo.root().join(&f.path), &pointer) {
            Ok(()) => done.push(f.path.clone()),
            Err(e) => eprintln!("gitgud: {} stays downloaded: {e}", f.path),
        }
    }
    if done.is_empty() {
        return Ok(());
    }
    git.run(
        repo.root(),
        &[
            "--literal-pathspecs",
            "add",
            "--pathspec-from-file=-",
            "--pathspec-file-nul",
        ],
        Some(done.join("\0").as_bytes()),
    )
    .map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adopting_edits_keeps_them_for_good() {
        let scene = |path: &str, build: bool, edited: bool| SceneShare {
            path: path.into(),
            build,
            on: true,
            edited,
            open: false,
            alone: Share::default(),
        };
        let file = |path: &str, edited: bool| PlanFile {
            path: path.into(),
            bytes: 1,
            part: Part::Kept,
            on_disk: true,
            edited,
            pack: 0,
        };
        let plan = LfsPlan {
            partial: true,
            state: PartialState::build(),
            build_scenes: Vec::new(),
            all_scenes: Vec::new(),
            total: Share::default(),
            parts: Parts::default(),
            on_disk: Share::default(),
            freeable: Share::default(),
            to_download: Share::default(),
            scenes: vec![
                scene("Assets/Main.unity", true, true),
                scene("Assets/Test.unity", false, true),
                scene("Assets/Old.unity", false, false),
            ],
            packs: Vec::new(),
            files: vec![
                file("Assets/Pack/Mine.png", true),
                file("Assets/Kept/Mine.png", true),
                file("Assets/Pack/Theirs.png", false),
            ],
            missing: Vec::new(),
            fetched_to_read: 0,
            unity_open: false,
        };
        let mut state = PartialState {
            kept: vec!["Assets/Kept".into()],
            ..PartialState::build()
        };
        assert!(adopt(&mut state, &plan));
        assert_eq!(state.scenes, ["Assets/Test.unity"]);
        assert_eq!(state.kept, ["Assets/Kept", "Assets/Pack/Mine.png"]);
        assert!(!adopt(&mut state, &plan), "once is enough");
    }
}
