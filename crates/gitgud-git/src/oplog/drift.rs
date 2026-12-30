use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use gix::bstr::BStr;
use rayon::prelude::*;
use serde::Serialize;

use super::restore::{TreeCache, changed, entry_in};
use super::state::{
    HeadState, MergeContent, State, branch_tip, branch_tips, branches_elsewhere, branches_to_move,
    head_state, movable_branches, parse_index, staged_differently, stash_log, tip_in,
};
use super::{Entry, LogStamp, OpEntry, OpLog, log_stamp, stash_changed};
use crate::branches::ahead_behind;
use crate::cli::GitCli;
use crate::repo::{EntryKind, Error, Repo, Status, read_err, rev_walk_excluding, short_oid};
use crate::snapshot::Snapshots;
use crate::sync::lock;

/// How many of its changes a [`Drift`] names.
const NAMED: usize = 3;

/// What happened to the repo after a recorded action, which undoing it would lose.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Drift {
    /// A few words, for the Undo button: `84 commits since`.
    pub short: String,
    /// The op log's line: `84 commits outside gitgud`.
    pub title: String,
    /// The whole reason, in a sentence or two.
    pub reason: String,
    /// Seconds since the Unix epoch, when git keeps it.
    pub time: Option<i64>,
    /// The newest or first few changes.
    pub changes: Vec<DriftChange>,
    /// How many more there are.
    pub more: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct DriftChange {
    /// The commit, `None` for a file.
    pub commit: Option<String>,
    /// A short commit id, or what happened to the file.
    pub label: String,
    /// The commit's subject, or the file's path.
    pub text: String,
}

/// The step a drift stands in the way of.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Step {
    Undo,
    Redo,
    Restore,
}

impl Step {
    pub fn new(undo: bool) -> Self {
        if undo { Self::Undo } else { Self::Redo }
    }

    pub fn refuse(self, drift: &Drift) -> Error {
        let done = match self {
            Self::Undo => "undone",
            Self::Redo => "redone",
            Self::Restore => "restored",
        };
        Error::Refused(format!("Nothing {done}. {}", drift.reason))
    }

    /// What the repo drifted from, in the middle of a sentence.
    fn since(self, action: &str) -> String {
        if self == Self::Redo {
            format!("undoing \"{action}\"")
        } else {
            format!("\"{action}\"")
        }
    }

    fn doing(self) -> &'static str {
        if self == Self::Redo {
            "Redoing"
        } else {
            "Undoing"
        }
    }
}

#[derive(Clone)]
enum Staged {
    Now,
    /// An index copy of the op log's.
    Kept(Option<String>),
}

/// Where the repo is, or would be once some actions are undone.
pub(super) struct Place {
    head: HeadState,
    staged: Staged,
    merge: Vec<(String, MergeContent)>,
    branches: HashMap<String, String>,
    stash: (Option<String>, Option<String>),
}

impl Place {
    fn set_branch(&mut self, name: &str, tip: Option<&str>) {
        match tip {
            Some(tip) => self.branches.insert(name.to_owned(), tip.to_owned()),
            None => self.branches.remove(name),
        };
    }

    /// Goes to where undoing `entry` leads.
    fn step_back(&mut self, entry: &Entry, moved: &[String]) {
        let to = &entry.before;
        for name in moved {
            self.set_branch(name, tip_in(to, name));
        }
        if let Some((name, tip)) = &to.rebasing {
            self.set_branch(name, tip.as_deref());
        }
        if let HeadState::Branch { name, tip } = &to.head {
            self.set_branch(name, tip.as_deref());
        }
        self.head.clone_from(&to.head);
        self.staged = Staged::Kept(to.index.clone());
        self.merge.clone_from(&to.merge);
        if stash_changed(entry) {
            self.stash = (to.stash_ref.clone(), to.stash_log.clone());
        }
    }
}

type IndexNow = (Arc<gix::index::File>, u64);

/// What comparing the repo with the log costs to read again.
#[derive(Default, Clone)]
struct DriftCache {
    /// The action Ctrl+Z undoes, with its paths, as of a version of `log.json`.
    newest: Option<(LogStamp, Option<Arc<Entry>>)>,
    /// A hash of what each index copy stages.
    kept: HashMap<String, u64>,
    now: Option<IndexNow>,
    /// The commits between two tips, `None` when one doesn't follow the other.
    between: HashMap<(String, String), Option<Commits>>,
}

#[derive(Clone)]
struct Commits {
    count: usize,
    time: Option<i64>,
    newest: Vec<DriftChange>,
}

impl OpLog {
    /// Why Ctrl+Z can't undo the newest action, `None` when it can or there is none. Edits
    /// to its files are looked for in `status`, once the files are read. When it can't tell,
    /// it says so on stderr and answers `None`: undoing checks again.
    pub fn undo_drift(&self, repo: &Repo, status: Option<&Status>) -> Option<Drift> {
        let find = || {
            let Some(entry) = self.newest(repo)? else {
                return Ok(None);
            };
            let moved = branches_to_move(repo, &entry)?;
            let place = self.here(repo)?;
            if let Some(drift) =
                self.drift(repo, &place, &entry, &entry.after, &moved, Step::Undo)?
            {
                return Ok(Some(drift));
            }
            status.map_or(Ok(None), |status| edited_in(repo, &entry, status))
        };
        find().unwrap_or_else(unfound)
    }

    /// Every entry, newest first, with what happened to the repo between them.
    ///
    /// # Errors
    /// [`Error::Read`] when the log can't be read.
    pub fn listed(&self, repo: &Repo, status: &Status) -> Result<Vec<OpEntry>, Error> {
        let entries = self.entries()?;
        self.read_ahead(repo, &entries);
        let elsewhere = branches_elsewhere(repo)?;
        let mut place = self.here(repo)?;
        let mut reachable = true;
        let mut newest = true;
        let mut listed = Vec::with_capacity(entries.len());
        for entry in entries.iter().rev() {
            let mut row = OpEntry::from(entry);
            if !entry.undone {
                let moved = movable_branches(entry, &elsewhere);
                let found = match &moved {
                    Ok(moved) => self.drift(repo, &place, entry, &entry.after, moved, Step::Undo),
                    Err(e) => Err(Error::Refused(e.to_string())),
                };
                row.drift = match found {
                    Ok(None) if newest => edited_in(repo, entry, status),
                    found => found,
                }
                .unwrap_or_else(unfound);
                newest = false;
                reachable &= row.drift.is_none();
                place.step_back(entry, &moved.unwrap_or_default());
            }
            row.reachable = reachable;
            listed.push(row);
        }
        Ok(listed)
    }

    /// Hashes the index copies `entries` need compared, all at once: a big repo's take a while.
    fn read_ahead(&self, repo: &Repo, entries: &[Entry]) {
        let active: Vec<&Entry> = entries.iter().filter(|e| !e.undone).collect();
        let copies: HashSet<&Option<String>> = active
            .windows(2)
            .map(|pair| [&pair[0].after.index, &pair[1].before.index])
            .filter(|[then, now]| then != now)
            .flatten()
            .collect();
        copies.into_par_iter().for_each(|name| {
            // One that can't be read says so when its entry is compared.
            let _ = self.staged_hash(repo, name);
        });
    }

    /// Refuses unless every active entry from the newest to `target` can be undone, one after
    /// the other: a restore moves nothing rather than stopping on the way.
    pub(super) fn ensure_reaches(
        &self,
        repo: &Repo,
        git: &GitCli,
        entries: &[Entry],
        target: usize,
    ) -> Result<(), Error> {
        let mut place = self.here(repo)?;
        let gix = repo.gix();
        let mut cache = TreeCache::new(&gix);
        // How each file is once the entries so far are undone, and as the first of them left it.
        let mut files = HashMap::new();
        let mut left: Vec<(String, _, &Entry)> = Vec::new();
        let mut replaced = Vec::new();
        for entry in entries[target..].iter().rev().filter(|e| !e.undone) {
            let moved = branches_to_move(repo, entry)?;
            if let Some(drift) =
                self.drift(repo, &place, entry, &entry.after, &moved, Step::Restore)?
            {
                return Err(Step::Restore.refuse(&drift));
            }
            place.step_back(entry, &moved);
            let (Some(after), Some(before)) = (&entry.after.worktree, &entry.before.worktree)
            else {
                continue;
            };
            let mut paths = self.paths_of(entry)?;
            let mut seen_paths = HashSet::with_capacity(paths.len());
            paths.retain(|p| seen_paths.insert(p.clone()));
            replaced.extend(changed(repo, &paths, after, before)?);
            for path in paths {
                let expected = cache.entry_in(after, &path)?;
                let undone = cache.entry_in(before, &path)?;
                match files.insert(path.clone(), undone) {
                    Some(there) if there != expected => {
                        return Err(Step::Restore.refuse(&edited(
                            Step::Restore,
                            &entry.action,
                            &[path],
                        )));
                    }
                    Some(_) => {}
                    None => left.push((path, expected, entry)),
                }
            }
        }
        if left.is_empty() {
            return Ok(());
        }
        let paths: Vec<String> = left.iter().map(|(path, ..)| path.clone()).collect();
        let now = Snapshots::for_repo(repo).take_scoped(repo, git, &paths)?;
        for (path, expected, entry) in left {
            if cache.entry_in(&now, &path)? != expected {
                return Err(Step::Restore.refuse(&edited(Step::Restore, &entry.action, &[path])));
            }
        }
        replaced.sort();
        replaced.dedup();
        repo.ensure_replaceable(&replaced, "restore the repo")
    }

    /// Where the repo is now.
    pub(super) fn here(&self, repo: &Repo) -> Result<Place, Error> {
        Ok(Place {
            head: head_state(repo)?,
            staged: Staged::Now,
            merge: self.merge_files()?,
            branches: branch_tips(repo)?.into_iter().collect(),
            stash: (branch_tip(repo, "refs/stash")?, stash_log(repo)?),
        })
    }

    /// What differs between `place` and `expected`, one side of `entry`, besides its files.
    pub(super) fn drift(
        &self,
        repo: &Repo,
        place: &Place,
        entry: &Entry,
        expected: &State,
        moved: &[String],
        step: Step,
    ) -> Result<Option<Drift>, Error> {
        let since = step.since(&entry.action);
        if let Some(drift) = operation_drift(&expected.merge, &place.merge, &since) {
            return Ok(Some(drift));
        }
        if place.head != expected.head {
            return self
                .head_drift(repo, &expected.head, &place.head, &since)
                .map(Some);
        }
        let rebased = expected
            .rebasing
            .iter()
            .map(|(name, tip)| (name, tip.as_deref()));
        let tips = moved.iter().map(|name| (name, tip_in(expected, name)));
        for (name, then) in rebased.chain(tips) {
            let now = place.branches.get(name).map(String::as_str);
            if now != then {
                return branch_drift(repo, name, then, now, &since, step).map(Some);
            }
        }
        if stash_changed(entry)
            && (&place.stash.0, &place.stash.1) != (&expected.stash_ref, &expected.stash_log)
        {
            return Ok(Some(Drift::plain(
                "the stash list changed",
                "The stash list changed outside gitgud",
                format!("The stash list changed outside gitgud after {since}."),
            )));
        }
        self.staged_drift(repo, &expected.index, &place.staged, &since)
    }

    fn newest(&self, repo: &Repo) -> Result<Option<Arc<Entry>>, Error> {
        let Some(stamp) = log_stamp(&self.files.path("log.json"))? else {
            return Ok(None);
        };
        let slot = repo.caches.get_carry::<DriftCache>(false);
        if let Some((cached, entry)) = &lock(&slot).newest
            && *cached == stamp
        {
            return Ok(entry.clone());
        }
        let mut newest = self.load()?.into_iter().rfind(|e| !e.undone);
        if let Some(entry) = &mut newest {
            entry.paths = self.paths_of(entry)?;
        }
        let newest = newest.map(Arc::new);
        lock(&slot).newest = Some((stamp, newest.clone()));
        Ok(newest)
    }

    fn head_drift(
        &self,
        repo: &Repo,
        then: &HeadState,
        now: &HeadState,
        since: &str,
    ) -> Result<Drift, Error> {
        let name = |head: &HeadState| match head {
            HeadState::Branch { name, .. } => short_branch(name).to_owned(),
            HeadState::Detached { id } => format!("commit {}", short_oid(id)),
        };
        match (then, now) {
            (HeadState::Branch { name: a, tip: old }, HeadState::Branch { name: b, tip: new })
                if a == b =>
            {
                let commits = match (old, new) {
                    (Some(old), Some(new)) => commits_between(repo, old, new)?,
                    _ => None,
                };
                let Some(Commits {
                    count,
                    time,
                    newest,
                }) = commits
                else {
                    let branch = name(then);
                    return Ok(Drift::plain(
                        &format!("{branch} was moved"),
                        &format!("{branch} was moved outside gitgud"),
                        format!("{branch} was moved outside gitgud after {since}."),
                    ));
                };
                let commits = plural(count, "commit");
                let were = if count == 1 { "was" } else { "were" };
                Ok(Drift {
                    short: format!("{commits} since"),
                    title: format!("{commits} outside gitgud"),
                    reason: format!("{commits} {were} made outside gitgud after {since}."),
                    time,
                    more: count - newest.len(),
                    changes: newest,
                })
            }
            _ => {
                let (then, now) = (name(then), name(now));
                Ok(Drift::plain(
                    &format!("{now} is checked out"),
                    &format!("{now} checked out outside gitgud"),
                    format!("You did this on {then}, and {now} is checked out now."),
                ))
            }
        }
    }

    fn staged_drift(
        &self,
        repo: &Repo,
        then: &Option<String>,
        now: &Staged,
        since: &str,
    ) -> Result<Option<Drift>, Error> {
        let same = match now {
            Staged::Now => self.staged_hash(repo, then)? == staged_hash_now(repo)?,
            Staged::Kept(now) => {
                then == now || self.staged_hash(repo, then)? == self.staged_hash(repo, now)?
            }
        };
        if same {
            return Ok(None);
        }
        let hash_kind = repo.gix().object_hash();
        let read = |name: &Option<String>| match name {
            Some(name) => parse_index(&self.files.read_index(name)?, hash_kind),
            None => parse_index(&[], hash_kind),
        };
        let then = read(then)?;
        let (index, kept);
        let now: &gix::index::State = match now {
            Staged::Now => {
                index = repo.cached_index()?;
                &index
            }
            Staged::Kept(name) => {
                kept = read(name)?;
                &kept
            }
        };
        let paths = staged_differently(&then, now);
        let has = |index: &gix::index::State, path: &BStr| index.entry_range(path).is_some();
        let changes = paths.iter().take(NAMED).map(|path| DriftChange {
            commit: None,
            label: match (has(&then, path), has(now, path)) {
                (false, _) => "added",
                (_, false) => "removed",
                _ => "changed",
            }
            .to_owned(),
            text: path.to_string(),
        });
        let files = format!("{} changed", plural(paths.len(), "staged file"));
        Ok(Some(Drift {
            title: format!("{files} outside gitgud"),
            reason: format!("{files} outside gitgud after {since}."),
            time: None,
            changes: changes.collect(),
            more: paths.len().saturating_sub(NAMED),
            short: files,
        }))
    }

    /// A hash of what the index copy `name` stages.
    fn staged_hash(&self, repo: &Repo, name: &Option<String>) -> Result<u64, Error> {
        let hash_kind = repo.gix().object_hash();
        let Some(name) = name else {
            return Ok(hash_staged(&gix::index::State::new(hash_kind)));
        };
        let slot = repo.caches.get_carry::<DriftCache>(false);
        if let Some(hash) = lock(&slot).kept.get(name) {
            return Ok(*hash);
        }
        let hash = hash_staged(&parse_index(&self.files.read_index(name)?, hash_kind)?);
        lock(&slot).kept.insert(name.clone(), hash);
        Ok(hash)
    }
}

impl Drift {
    fn plain(short: &str, title: &str, reason: String) -> Self {
        Self {
            short: short.to_owned(),
            title: title.to_owned(),
            reason,
            time: None,
            changes: Vec::new(),
            more: 0,
        }
    }
}

/// What to show when looking for a drift failed. One lost index copy mustn't hide the repo
/// or the rest of its log.
fn unfound(err: Error) -> Option<Drift> {
    if let Error::Refused(reason) = err {
        return Some(Drift::plain(
            "a branch is in another worktree",
            "A branch is checked out in another worktree",
            format!("{reason}."),
        ));
    }
    eprintln!("gitgud: can't tell what changed since the last action: {err}");
    None
}

/// Files the step would write over, edited since `action`.
pub(super) fn edited(step: Step, action: &str, paths: &[String]) -> Drift {
    let first = paths
        .first()
        .map_or("a file", |path| path.rsplit('/').next().unwrap_or(path));
    let (files, were) = match paths.len() {
        0 | 1 => (first.to_owned(), "was"),
        n => (format!("{first} and {} more", n - 1), "were"),
    };
    Drift {
        short: format!("{files} edited since"),
        title: format!("{files} edited"),
        reason: format!(
            "{files} {were} edited after {}. {} would overwrite {}.",
            step.since(action),
            step.doing(),
            if paths.len() > 1 {
                "those edits"
            } else {
                "that edit"
            },
        ),
        time: None,
        changes: paths
            .iter()
            .take(NAMED)
            .map(|path| DriftChange {
                commit: None,
                label: "edited".to_owned(),
                text: path.clone(),
            })
            .collect(),
        more: paths.len().saturating_sub(NAMED),
    }
}

/// The files of `entry` that `status` shows changed though the action left them as staged.
/// One it left changed can't be told apart from here: undoing looks at its content.
fn edited_in(repo: &Repo, entry: &Entry, status: &Status) -> Result<Option<Drift>, Error> {
    let Some(tree) = &entry.after.worktree else {
        return Ok(None);
    };
    let dirty: Vec<&String> = status
        .entries
        .iter()
        .filter(|e| e.worktree.is_some() || e.kind == EntryKind::Untracked)
        .map(|e| &e.path)
        .collect();
    if dirty.is_empty() || entry.paths.is_empty() {
        return Ok(None);
    }
    let own: HashSet<&String> = entry.paths.iter().collect();
    let index = repo.cached_index()?;
    let mut paths = Vec::new();
    for path in dirty.into_iter().filter(|path| own.contains(path)) {
        let staged = index
            .entry_by_path_and_stage(path.as_str().into(), gix::index::entry::Stage::Unconflicted)
            .map(|e| e.id.to_string());
        if entry_in(repo, tree, path)?.map(|(id, _)| id) == staged {
            paths.push(path.clone());
        }
    }
    Ok((!paths.is_empty()).then(|| edited(Step::Undo, &entry.action, &paths)))
}

fn operation_drift(
    then: &[(String, MergeContent)],
    now: &[(String, MergeContent)],
    since: &str,
) -> Option<Drift> {
    let (then, now) = (markers(then), markers(now));
    if then == now {
        return None;
    }
    let kind = |markers: &[(&str, MergeContent)]| {
        markers.first().map(|(name, _)| match *name {
            "MERGE_HEAD" => "merge",
            "REVERT_HEAD" => "revert",
            "CHERRY_PICK_HEAD" | "sequencer/head" => "cherry-pick",
            _ => "rebase",
        })
    };
    Some(match (kind(&then), kind(&now)) {
        (None, Some(op)) => Drift::plain(
            &format!("a {op} is under way"),
            &format!("A {op} was started outside gitgud"),
            format!("A {op} was started outside gitgud. Finish or abort it first."),
        ),
        (Some(op), None) => Drift::plain(
            &format!("the {op} has ended"),
            &format!("The {op} ended outside gitgud"),
            format!("The {op} was finished or aborted outside gitgud after {since}."),
        ),
        (_, op) => {
            let op = op.unwrap_or("merge");
            Drift::plain(
                &format!("the {op} moved on"),
                &format!("The {op} moved on outside gitgud"),
                format!("The {op} moved on outside gitgud after {since}."),
            )
        }
    })
}

/// The files that tell which merge or sequencer op is under way, and where it is.
fn markers(files: &[(String, MergeContent)]) -> Vec<(&str, MergeContent)> {
    files
        .iter()
        .filter(|(name, _)| {
            matches!(
                name.as_str(),
                "MERGE_HEAD"
                    | "CHERRY_PICK_HEAD"
                    | "REVERT_HEAD"
                    | "rebase-merge/msgnum"
                    | "rebase-merge/orig-head"
                    | "rebase-apply/next"
                    | "rebase-apply/orig-head"
                    | "sequencer/head"
            )
        })
        .map(|(name, content)| (name.as_str(), content.trimmed_marker()))
        .collect()
}

fn branch_drift(
    repo: &Repo,
    name: &str,
    then: Option<&str>,
    now: Option<&str>,
    since: &str,
    step: Step,
) -> Result<Drift, Error> {
    let branch = short_branch(name);
    let did = match (then, now) {
        (Some(then), Some(now)) => {
            if commits_between(repo, then, now)?.is_some() {
                return Ok(Drift::plain(
                    &format!("{branch} has new commits"),
                    &format!("New commits on {branch} outside gitgud"),
                    format!(
                        "{branch} has new commits since. {} would drop them.",
                        step.doing()
                    ),
                ));
            }
            "moved"
        }
        (Some(_), None) => "deleted",
        (None, _) => "created",
    };
    Ok(Drift::plain(
        &format!("{branch} was {did}"),
        &format!("{branch} was {did} outside gitgud"),
        format!("{branch} was {did} outside gitgud after {since}."),
    ))
}

/// The commits `new` has over `old`, `None` when it doesn't only add to it.
fn commits_between(repo: &Repo, old: &str, new: &str) -> Result<Option<Commits>, Error> {
    let slot = repo.caches.get_carry::<DriftCache>(false);
    let key = (old.to_owned(), new.to_owned());
    if let Some(found) = lock(&slot).between.get(&key) {
        return Ok(found.clone());
    }
    let gix = repo.gix();
    let id = |hex: &str| gix::ObjectId::from_hex(hex.as_bytes()).map_err(read_err);
    let (old, new) = (id(old)?, id(new)?);
    // An old tip nothing points at any more may be gone.
    let found = if gix.has_object(old) {
        let (ahead, behind) = ahead_behind(&gix, new, old)?;
        if behind == 0 {
            let mut newest = Vec::new();
            let mut time = None;
            for info in rev_walk_excluding(&gix, new, [old])?.take(NAMED) {
                let id = info?.id;
                let commit = gix.find_commit(id).map_err(read_err)?;
                if time.is_none() {
                    time = Some(commit.time().map_err(read_err)?.seconds);
                }
                let id = id.to_string();
                newest.push(DriftChange {
                    label: short_oid(&id),
                    commit: Some(id),
                    text: commit.message().map_err(read_err)?.summary().to_string(),
                });
            }
            Some(Commits {
                count: ahead as usize,
                time,
                newest,
            })
        } else {
            None
        }
    } else {
        None
    };
    lock(&slot).between.insert(key, found.clone());
    Ok(found)
}

fn staged_hash_now(repo: &Repo) -> Result<u64, Error> {
    let index = repo.cached_index()?;
    let slot = repo.caches.get_carry::<DriftCache>(false);
    if let Some((cached, hash)) = &lock(&slot).now
        && Arc::ptr_eq(cached, &index)
    {
        return Ok(*hash);
    }
    let hash = hash_staged(&index);
    lock(&slot).now = Some((index, hash));
    Ok(hash)
}

fn hash_staged(index: &gix::index::State) -> u64 {
    let mut h = DefaultHasher::new();
    for e in index.entries() {
        let path: &[u8] = e.path(index);
        (path, e.id.as_slice(), e.mode.bits(), e.stage_raw()).hash(&mut h);
    }
    h.finish()
}

fn short_branch(name: &str) -> &str {
    name.strip_prefix("refs/heads/").unwrap_or(name)
}

fn plural(n: usize, one: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {one}s")
    }
}
