use std::collections::{BTreeMap, BTreeSet, HashMap};

use gix::ObjectId;
use serde::Serialize;

use crate::change_stats::{Rules, Stamp, stamp};
use crate::cli::GitCli;
use crate::clock::now_secs;
use crate::conflicts::merge_file;
use crate::diff::is_binary;
use crate::repo::{Error, Repo, read_err};
use crate::sync::lock;

/// Commits on the main branch older than this aren't news: a feature branch cut long ago
/// would otherwise flag everything trunk changed since.
const TRUNK_WINDOW: &str = "--since=7.days";

/// How a file both sides changed will merge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum Risk {
    /// LFS, binary, or deleted on one side: git can't merge it line by line.
    WontMerge,
    /// Text where both sides changed the same lines.
    MayConflict,
    /// Text changed in different places.
    Merges,
}

/// A file you changed that also changed on a remote branch since your merge base (R11-B).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct OverlapFile {
    /// The asset's path; its `.meta` is folded in.
    pub path: String,
    pub risk: Risk,
    /// The remote branch it changed on, e.g. `origin/PartyGame`.
    pub on: String,
    /// `on` is the main branch, not your upstream: pulling won't bring it, merging it will.
    pub trunk: bool,
    /// Authors of those commits, newest first, each once.
    pub authors: Vec<String>,
    pub commits: u32,
    /// Unix seconds of the newest of those commits.
    pub newest: i64,
    pub newest_commit: String,
    /// The working copy has changes to it (else only your unpushed commits do).
    pub dirty: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Overlap {
    /// The remote branches compared with, upstream first.
    pub against: Vec<String>,
    /// Won't-merge first, then newest first.
    pub files: Vec<OverlapFile>,
}

struct Theirs {
    commits: u32,
    authors: Vec<String>,
    newest: i64,
    newest_commit: String,
}

/// A remote branch to compare with.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Target {
    name: String,
    tip: ObjectId,
    /// The main branch, not your upstream.
    trunk: bool,
}

/// The last answer, given again while nothing it was read from moved.
#[derive(Debug, Clone)]
pub(crate) struct Kept {
    from: ReadFrom,
    /// The overlapping files as they were on disk.
    files: Vec<(String, Stamp)>,
    overlap: Overlap,
    /// Each text file's risk against (base, tip), with its stamp on disk then: a save
    /// re-merges only the files it moved.
    risks: HashMap<(ObjectId, ObjectId, String), (Stamp, Risk)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ReadFrom {
    head: ObjectId,
    targets: Vec<Target>,
    dirty: BTreeSet<String>,
    rules: Rules,
    /// Days since 1970, as the main branch's week moves on.
    day: i64,
}

/// Files changed both in your work (working copy and commits since the merge base) and on
/// your upstream, or on the main branch's last week when that's another branch. `None`
/// when there's nothing to compare with (no upstream, no `origin/HEAD` / main / master).
///
/// # Errors
/// Git or read failures.
pub fn overlap(git: &GitCli, repo: &Repo) -> Result<Option<Overlap>, Error> {
    overlap_with(git, repo, || repo.status())
}

pub fn overlap_with(
    git: &GitCli,
    repo: &Repo,
    read_status: impl FnOnce() -> Result<crate::repo::Status, Error>,
) -> Result<Option<Overlap>, Error> {
    let gix = repo.gix();
    let targets = targets(&gix)?;
    let head = gix.head().map_err(read_err)?.id().map(gix::Id::detach);
    let (false, Some(head)) = (targets.is_empty(), head) else {
        return Ok(None);
    };
    let status = read_status()?;
    let rules = Rules::read(repo, &status)?;
    let from = ReadFrom {
        head,
        targets,
        dirty: status.entries.into_iter().map(|e| e.path).collect(),
        rules,
        day: now_secs() / 86_400,
    };
    #[derive(Default, Clone)]
    struct OverlapCache(Option<Kept>);

    let on_disk = |path: &str| stamp(&repo.root().join(path));
    let slot = repo.caches.get_carry::<OverlapCache>(false);
    let kept = || lock(&slot);
    if let Some(last) = kept().0.as_ref()
        && last.from == from
        && last.files.iter().all(|(p, s)| on_disk(p) == *s)
    {
        return Ok(Some(last.overlap.clone()));
    }
    // The attributes decide how a file reads from disk: new ones re-merge everything.
    let old_risks = kept()
        .0
        .as_ref()
        .filter(|k| k.from.rules == from.rules)
        .map(|k| k.risks.clone())
        .unwrap_or_default();
    let mut risks = HashMap::new();
    let mut pipeline = None;
    let dirty = &from.dirty;
    let mut compared = Vec::new();
    let mut seen = BTreeSet::new();
    let mut files = Vec::new();
    for Target { name, tip, trunk } in &from.targets {
        let Some(base) = gix.merge_base(head, *tip).map_err(read_err)? else {
            continue;
        };
        let base = base.detach();
        if base == *tip {
            continue;
        }
        let theirs = their_changes(git, repo, base, *tip, *trunk)?;
        if theirs.is_empty() {
            continue;
        }
        let mut mine: BTreeSet<String> = nul_paths(&git.run(
            repo.root(),
            &[
                "diff",
                "--no-renames",
                "--name-only",
                "-z",
                &base.to_string(),
                &head.to_string(),
                "--",
            ],
            None,
        )?);
        mine.extend(dirty.iter().cloned());
        let both: Vec<&String> = mine.iter().filter(|p| theirs.contains_key(*p)).collect();
        if both.is_empty() {
            continue;
        }
        compared.extend(both.iter().map(|p| ((*p).clone(), on_disk(p))));
        let attrs = merge_attrs(git, repo, &both)?;
        let mut grouped: BTreeMap<String, OverlapFile> = BTreeMap::new();
        for path in both {
            let asset = asset_of(path).to_owned();
            if seen.contains(&asset) {
                continue;
            }
            let risk = if attrs.contains(path) {
                Risk::WontMerge
            } else {
                let key = (base, *tip, path.clone());
                let now = on_disk(path);
                let risk = match old_risks.get(&key) {
                    Some((was, risk)) if *was == now => *risk,
                    _ => text_risk(git, repo, &gix, &mut pipeline, base, *tip, path)?,
                };
                risks.insert(key, (now, risk));
                risk
            };
            let t = &theirs[path];
            let is_dirty = dirty.contains(path);
            let entry = grouped.entry(asset.clone()).or_insert_with(|| OverlapFile {
                path: asset,
                risk,
                on: name.clone(),
                trunk: *trunk,
                authors: Vec::new(),
                commits: 0,
                newest: t.newest,
                newest_commit: t.newest_commit.clone(),
                dirty: false,
            });
            entry.risk = entry.risk.min(risk);
            entry.dirty |= is_dirty;
            entry.commits = entry.commits.max(t.commits);
            if t.newest > entry.newest {
                entry.newest = t.newest;
                entry.newest_commit.clone_from(&t.newest_commit);
            }
            for a in &t.authors {
                if !entry.authors.contains(a) {
                    entry.authors.push(a.clone());
                }
            }
        }
        seen.extend(grouped.keys().cloned());
        files.extend(grouped.into_values());
    }
    files.sort_by(|a, b| a.risk.cmp(&b.risk).then(b.newest.cmp(&a.newest)));
    let overlap = Overlap {
        against: from.targets.iter().map(|t| t.name.clone()).collect(),
        files,
    };
    kept().0 = Some(Kept {
        from,
        files: compared,
        overlap: overlap.clone(),
        risks,
    });
    Ok(Some(overlap))
}

/// The repo-local config key that turns the main-branch check off (default on).
const MAIN_CHECK_KEY: &str = "gitgud.overlapMain";

/// Whether the radar also checks the main branch's last week in this repo.
///
/// # Errors
/// A value that isn't a bool.
pub fn main_check(repo: &Repo) -> Result<bool, Error> {
    checks_main(&repo.gix())
}

fn checks_main(gix: &gix::Repository) -> Result<bool, Error> {
    let set = gix.config_snapshot().try_boolean(MAIN_CHECK_KEY);
    Ok(set.map_err(read_err)?.unwrap_or(true))
}

/// Turns the main-branch check on (removes the key) or off, in the repo's local config.
///
/// # Errors
/// Git failures.
pub fn set_main_check(git: &GitCli, repo: &Repo, on: bool) -> Result<(), Error> {
    if !on {
        git.run(
            repo.root(),
            &["config", "--local", MAIN_CHECK_KEY, "false"],
            None,
        )?;
        return Ok(());
    }
    crate::config::unset_config_key(git, repo.root(), Some("--local"), MAIN_CHECK_KEY)
}

fn primary_remote(gix: &gix::Repository, upstream: Option<&str>) -> Option<String> {
    let remote_names: Vec<String> = gix.remote_names().iter().map(|n| n.to_string()).collect();
    if let Some(up) = upstream
        && let Some(matched) = remote_names
            .iter()
            .filter(|n| up.starts_with(n.as_str()) && up[n.len()..].starts_with('/'))
            .max_by_key(|n| n.len())
    {
        return Some(matched.clone());
    }
    if let Ok(Some(head)) = gix.head_ref()
        && let Some(Ok(r)) = head.remote(gix::remote::Direction::Fetch)
        && let Some(name) = r.name()
    {
        return Some(name.as_bstr().to_string());
    }
    if remote_names.iter().any(|r| r == "origin") {
        Some("origin".to_owned())
    } else {
        remote_names.into_iter().next()
    }
}

/// The upstream, then the main branch when it's another branch and the repo hasn't turned
/// that check off.
fn targets(gix: &gix::Repository) -> Result<Vec<Target>, Error> {
    let target = |full: &str, trunk: bool| -> Result<Option<Target>, Error> {
        let Some(mut r) = gix.try_find_reference(full).map_err(read_err)? else {
            return Ok(None);
        };
        Ok(Some(Target {
            name: r.name().shorten().to_string(),
            tip: r.peel_to_id().map_err(read_err)?.detach(),
            trunk,
        }))
    };
    let mut out = Vec::new();
    if let Some(head) = gix.head_name().map_err(read_err)?
        && let Some(up) =
            gix.branch_remote_tracking_ref_name(head.as_ref(), gix::remote::Direction::Fetch)
    {
        out.extend(target(&up.map_err(read_err)?.as_bstr().to_string(), false)?);
    }
    if !checks_main(gix)? {
        return Ok(out);
    }
    let Some(remote) = primary_remote(gix, out.first().map(|t| t.name.as_str())) else {
        return Ok(out);
    };
    let remote = format!("refs/remotes/{remote}");
    let remote_head = gix
        .try_find_reference(&format!("{remote}/HEAD"))
        .map_err(read_err)?
        .and_then(|r| Some(r.target().try_name()?.as_bstr().to_string()));
    let candidates = remote_head
        .into_iter()
        .chain([format!("{remote}/main"), format!("{remote}/master")]);
    for full in candidates {
        if let Some(trunk) = target(&full, true)? {
            if !out.iter().any(|t| t.name == trunk.name) {
                out.push(trunk);
            }
            break;
        }
    }
    Ok(out)
}

/// Paths changed on `tip` since `base`, with who and when.
fn their_changes(
    git: &GitCli,
    repo: &Repo,
    base: ObjectId,
    tip: ObjectId,
    trunk: bool,
) -> Result<HashMap<String, Theirs>, Error> {
    let range = format!("{base}..{tip}");
    let mut args = vec![
        "log",
        "-m",
        "--first-parent",
        "--no-renames",
        "--name-only",
        "-z",
        "--format=%x1e%H%x1f%an%x1f%ct",
    ];
    if trunk {
        args.push(TRUNK_WINDOW);
    }
    args.extend([range.as_str(), "--"]);
    let out = git.run(repo.root(), &args, None)?;
    let mut map: HashMap<String, Theirs> = HashMap::new();
    for record in out.split('\x1e').filter(|r| !r.is_empty()) {
        let mut parts = record.splitn(3, '\x1f');
        let (Some(id), Some(author), Some(rest)) = (parts.next(), parts.next(), parts.next())
        else {
            return Err(Error::Read(format!(
                "unexpected git log output: {record:?}"
            )));
        };
        let (time_raw, raw_paths) = rest.split_once('\0').unwrap_or((rest, ""));
        let time: i64 = time_raw
            .trim()
            .parse()
            .map_err(|_| Error::Read(format!("unexpected commit time {time_raw:?}")))?;
        let paths_part = raw_paths
            .strip_prefix('\r')
            .unwrap_or(raw_paths)
            .strip_prefix('\n')
            .unwrap_or(raw_paths);
        for path in paths_part.split('\0').filter(|p| !p.is_empty()) {
            let t = map.entry(path.to_owned()).or_insert_with(|| Theirs {
                commits: 0,
                authors: Vec::new(),
                newest: time,
                newest_commit: id.to_owned(),
            });
            t.commits += 1;
            if !t.authors.iter().any(|a| a == author) {
                t.authors.push(author.to_owned());
            }
        }
    }
    Ok(map)
}

/// The paths git won't merge as text: LFS, or `merge` unset / `binary`.
fn merge_attrs(git: &GitCli, repo: &Repo, paths: &[&String]) -> Result<BTreeSet<String>, Error> {
    Ok(repo
        .attributes(git, paths, &["filter", "merge"])?
        .into_iter()
        .filter(|(_, attr, value)| {
            (attr == "filter" && value == "lfs")
                || (attr == "merge" && (value == "unset" || value == "binary"))
        })
        .map(|(path, _, _)| path)
        .collect())
}

#[cfg(feature = "test-util")]
thread_local! {
    static MERGES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many files this thread's overlap runs have merged with `git merge-file`.
#[cfg(feature = "test-util")]
#[must_use]
pub fn merges_run() -> usize {
    MERGES.get()
}

/// A run's filter pipeline, made at its first text file.
type Pipeline<'r> = Option<(
    gix::filter::Pipeline<'r>,
    gix::worktree::IndexPersistedOrInMemory,
)>;

/// Merges base, `tip`'s version and the work tree's (all in git form) with `merge-file`,
/// writing nothing to the work tree.
fn text_risk<'r>(
    git: &GitCli,
    repo: &Repo,
    gix: &'r gix::Repository,
    pipeline: &mut Pipeline<'r>,
    base: ObjectId,
    tip: ObjectId,
    path: &str,
) -> Result<Risk, Error> {
    use crate::diff::{DiffBlob, MAX_DIFF_BYTES, blob_at_bounded};
    use std::io::Read as _;

    let blob = |id: ObjectId| -> Result<Option<DiffBlob>, Error> {
        let commit = gix.find_commit(id).map_err(read_err)?;
        blob_at_bounded(gix, &commit, path, MAX_DIFF_BYTES)
    };
    if let Ok(full) = crate::paths::work_tree_path(repo.root(), path)
        && let Ok(meta) = std::fs::symlink_metadata(&full)
        && meta.is_file()
    {
        if meta.len() > MAX_DIFF_BYTES as u64 {
            return Ok(Risk::WontMerge);
        }
        if let Ok(mut file) = std::fs::File::open(&full) {
            let mut sniff = [0u8; 8000];
            if let Ok(n) = file.read(&mut sniff)
                && is_binary(&sniff[..n])
            {
                return Ok(Risk::WontMerge);
            }
        }
    }
    let (pipeline, index) = match pipeline {
        Some(p) => p,
        None => pipeline.insert(gix.filter_pipeline(None).map_err(read_err)?),
    };
    let mine = repo.worktree_as_git_with(pipeline, index, path)?;
    let (theirs, mine) = match (blob(tip)?, mine) {
        (Some(DiffBlob::Bytes(t)), Some(m)) => (t, m),
        (Some(DiffBlob::TooBig(_)), _) => return Ok(Risk::WontMerge),
        (None, None) => return Ok(Risk::Merges),
        _ => return Ok(Risk::WontMerge),
    };
    let old = match blob(base)? {
        Some(DiffBlob::Bytes(b)) => b,
        Some(DiffBlob::TooBig(_)) => return Ok(Risk::WontMerge),
        None => Vec::new(),
    };
    if is_binary(&old) || is_binary(&theirs) || is_binary(&mine) {
        return Ok(Risk::WontMerge);
    }
    #[cfg(feature = "test-util")]
    MERGES.set(MERGES.get() + 1);
    Ok(match merge_file(git, repo, &mine, &old, &theirs)? {
        Some(_) => Risk::Merges,
        None => Risk::MayConflict,
    })
}

fn asset_of(path: &str) -> &str {
    path.strip_suffix(".meta").unwrap_or(path)
}

fn nul_paths(out: &str) -> BTreeSet<String> {
    out.split('\0')
        .filter(|p| !p.is_empty())
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meta_folds_into_its_asset() {
        assert_eq!(asset_of("Assets/Lobby.unity.meta"), "Assets/Lobby.unity");
        assert_eq!(asset_of("Assets/Lobby.unity"), "Assets/Lobby.unity");
        assert_eq!(asset_of("Assets/Folder.meta"), "Assets/Folder");
    }

    #[test]
    fn risks_sort_worst_first() {
        let mut r = vec![Risk::Merges, Risk::WontMerge, Risk::MayConflict];
        r.sort();
        assert_eq!(r, [Risk::WontMerge, Risk::MayConflict, Risk::Merges]);
    }

    #[test]
    fn lines_split_nul_output_preserving_whitespace() {
        let got = nul_paths("a.cs\0b dir/c.unity\0 leadingspace.txt \0");
        assert_eq!(
            got.into_iter().collect::<Vec<_>>(),
            [" leadingspace.txt ", "a.cs", "b dir/c.unity"]
        );
    }
}
