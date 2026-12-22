mod include;
mod listing;
mod walk;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::cli::GitCli;
use crate::lfs::{lfs_is_hydrated, parse_lfs_pointer};
use crate::paths::{is_repo_path, read_present};
use crate::repo::{Error, Repo, read_err};
use crate::sync::lock;
use crate::task::{Cancel, Progress};
use crate::unity::find_unity_root;
use crate::unity_yaml::repo_guid_index;
use include::{include_config_path, restore_include_config, set_fetchinclude};
use listing::{LfsFile, LfsListingCache, checked_out, lfs_files};
use walk::{REFERENCING, Walk};

/// What a partial repo keeps downloaded (R10-B, R17, R18), saved in `.git/gitgud/lfs-partial.json`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", default)]
pub struct PartialState {
    /// Follow the scenes enabled in Build Settings.
    pub build_scenes: bool,
    /// More scenes or prefabs to keep working on, repo paths.
    pub scenes: Vec<String>,
    /// Packs, folders and files downloaded whole, kept until removed.
    pub kept: Vec<String>,
    /// Scenes switched off: build scenes, added ones, edited ones.
    pub off: Vec<String>,
    /// Packs set to Lean: their models' meshes come down only when a scene uses them.
    pub lean: Vec<String>,
    /// Packs the user has seen in the dialog; one that isn't here is new.
    pub seen: Vec<String>,
}

impl PartialState {
    /// The default for a repo made partial: the build's scenes.
    #[must_use]
    pub fn build() -> Self {
        Self {
            build_scenes: true,
            ..Self::default()
        }
    }

    /// Adds `scene`, switched on.
    pub fn follow(&mut self, scene: &str) {
        self.off.retain(|s| s != scene);
        if !self.scenes.iter().any(|s| s == scene) {
            self.scenes.push(scene.to_owned());
        }
    }
}

/// Bytes and files of one share of the LFS content.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Share {
    pub bytes: u64,
    pub files: usize,
}

impl Share {
    fn add(&mut self, bytes: u64) {
        self.bytes += bytes;
        self.files += 1;
    }
}

/// Why an LFS file is downloaded, or that it isn't (R18's five colours).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum Part {
    /// Used by a followed scene.
    Scenes,
    /// Loaded by Unity without a reference: code, plugins, `Resources`, `Editor`, outside `Assets/`.
    Always,
    /// Kept whole on request, or changed by you.
    Kept,
    /// A model's mesh, so every prop keeps its shape in Unity (R17-V2).
    Shapes,
    /// Not downloaded.
    Cloud,
}

/// The LFS content split by [`Part`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Parts {
    pub scenes: Share,
    pub always: Share,
    pub kept: Share,
    pub shapes: Share,
    pub cloud: Share,
}

impl Parts {
    fn add(&mut self, part: Part, bytes: u64) {
        match part {
            Part::Scenes => &mut self.scenes,
            Part::Always => &mut self.always,
            Part::Kept => &mut self.kept,
            Part::Shapes => &mut self.shapes,
            Part::Cloud => &mut self.cloud,
        }
        .add(bytes);
    }
}

/// How much of a pack comes down.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum Level {
    /// Only what the scenes use.
    Lean,
    /// That plus its models' meshes (the default).
    Auto,
    /// The whole pack, kept.
    All,
}

/// One LFS file at HEAD in a plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PlanFile {
    pub path: String,
    pub bytes: u64,
    pub part: Part,
    /// Downloaded in the work tree now.
    pub on_disk: bool,
    /// Changed in the working copy or in a commit not pushed yet.
    pub edited: bool,
    /// Index into [`LfsPlan::packs`].
    pub pack: usize,
}

/// A scene the dialog shows as a chip.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SceneShare {
    pub path: String,
    /// Enabled in Build Settings.
    pub build: bool,
    /// Followed.
    pub on: bool,
    /// Changed in the working copy or in a commit not pushed yet.
    pub edited: bool,
    /// Open in Unity now (`Library/LastSceneManagerSetup.txt`).
    pub open: bool,
    /// LFS bytes only this scene brings (for one that's off: what switching it on adds).
    pub alone: Share,
}

/// The first folder that holds a pack (R18 question 4), with its numbers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Pack {
    pub path: String,
    pub level: Level,
    pub total: Share,
    pub parts: Parts,
    pub on_disk: Share,
    /// Downloaded but not wanted: what "Free" gives back.
    pub freeable: Share,
    /// Every model file in the pack, downloaded or not.
    pub meshes: Share,
    /// Followed scenes that use something in it.
    pub used_by: Vec<String>,
    /// Not seen in the dialog before.
    pub new: bool,
    /// Under a `DEBUG` folder: someone's sandbox.
    pub sandbox: bool,
    /// Up to three of its prefabs, for the card's pictures.
    pub prefabs: Vec<String>,
}

/// What a [`PartialState`] downloads in a repo, and what it leaves out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LfsPlan {
    /// Whether the repo is partial now (a state is saved).
    pub partial: bool,
    pub state: PartialState,
    /// The scenes enabled in Build Settings.
    pub build_scenes: Vec<String>,
    /// Every scene in the repo, to pick more from.
    pub all_scenes: Vec<String>,
    /// LFS files at HEAD.
    pub total: Share,
    pub parts: Parts,
    /// Downloaded in the work tree now.
    pub on_disk: Share,
    /// Downloaded but not wanted: what "Free" gives back.
    pub freeable: Share,
    /// Wanted but not downloaded yet.
    pub to_download: Share,
    pub scenes: Vec<SceneShare>,
    /// Largest first.
    pub packs: Vec<Pack>,
    pub files: Vec<PlanFile>,
    /// Chosen scenes or kept paths that aren't in the repo.
    pub missing: Vec<String>,
    /// LFS-stored scenes and prefabs downloaded to follow their references.
    pub fetched_to_read: usize,
    /// Unity has the project open: "Free" waits until it closes.
    pub unity_open: bool,
}

impl LfsPlan {
    /// Recounts every total from [`Self::files`].
    fn tally(&mut self) {
        self.total = Share::default();
        self.parts = Parts::default();
        self.on_disk = Share::default();
        self.freeable = Share::default();
        self.to_download = Share::default();
        for p in &mut self.packs {
            p.total = Share::default();
            p.parts = Parts::default();
            p.on_disk = Share::default();
            p.freeable = Share::default();
            p.meshes = Share::default();
        }
        for f in &self.files {
            let pack = &mut self.packs[f.pack];
            self.total.add(f.bytes);
            pack.total.add(f.bytes);
            self.parts.add(f.part, f.bytes);
            pack.parts.add(f.part, f.bytes);
            if is_mesh(&f.path) {
                pack.meshes.add(f.bytes);
            }
            if f.on_disk {
                self.on_disk.add(f.bytes);
                pack.on_disk.add(f.bytes);
            }
            match (f.part, f.on_disk) {
                (Part::Cloud, true) => {
                    self.freeable.add(f.bytes);
                    pack.freeable.add(f.bytes);
                }
                (Part::Cloud, false) | (_, true) => {}
                (_, false) => self.to_download.add(f.bytes),
            }
        }
    }
}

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

const STATE_FILE: &str = "gitgud/lfs-partial.json";
/// Automatic downloads above this ask first (R17-B6).
pub const ASK_ABOVE: u64 = 500 << 20;

/// [`ASK_ABOVE`], or in debug builds `GITGUD_LFS_ASK_ABOVE` (bytes), so e2e tests can
/// reach the limit with small files.
#[must_use]
pub fn ask_above() -> u64 {
    crate::debug_env("GITGUD_LFS_ASK_ABOVE").unwrap_or(ASK_ABOVE)
}
/// Model files Unity imports a mesh from.
const MESH_EXTS: &[&str] = &[
    "fbx", "obj", "blend", "dae", "3ds", "dxf", "max", "ma", "mb",
];
/// Loaded by Unity without a GUID reference.
const ALWAYS_DIRS: &[&str] = &[
    "Resources",
    "Editor",
    "StreamingAssets",
    "Gizmos",
    "Editor Default Resources",
    "AddressableAssetsData",
];
const ALWAYS_EXTS: &[&str] = &["dll", "so", "bundle", "jar", "aar", "a", "dylib", "cs"];
/// Folders whose children are packs.
const PACK_PARENTS: &[&str] = &["EXTERNAL_PACKS", "Plugins", "DEBUG"];
/// Prefabs named per pack for its pictures.
const PICTURES: usize = 3;
/// Longest pattern list passed on one command line (Windows caps it near 32k).
const ARG_BUDGET: usize = 24_000;

/// The saved state of repo `repo`, when it is partial.
///
/// # Errors
/// [`Error::Read`] when the state file can't be read or parsed.
pub fn load_state(repo: &Repo) -> Result<Option<PartialState>, Error> {
    let file = repo.git_dir().join(STATE_FILE);
    match std::fs::read(&file) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|e| Error::Read(format!("{}: {e}", file.display()))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(read_err(e)),
    }
}

/// Saves `state` without downloading anything.
///
/// # Errors
/// [`Error::Read`] when the file can't be written.
pub fn save(repo: &Repo, state: &PartialState) -> Result<(), Error> {
    save_state(repo, Some(state))
}

/// Records newly seen packs on disk when a partial state exists, without re-planning.
/// Returns `true` when `state.seen` actually changed.
pub fn save_seen(repo: &Repo, seen: &[String]) -> Result<bool, Error> {
    let Some(mut state) = load_state(repo)? else {
        return Ok(false);
    };
    let mut changed = false;
    for pack in seen {
        if !state.seen.contains(pack) {
            state.seen.push(pack.clone());
            changed = true;
        }
    }
    if changed {
        save_state(repo, Some(&state))?;
    }
    Ok(changed)
}

fn save_state(repo: &Repo, state: Option<&PartialState>) -> Result<(), Error> {
    let file = repo.git_dir().join(STATE_FILE);
    match state {
        Some(s) => {
            let json = serde_json::to_vec_pretty(s).expect("state serializes");
            crate::atomic_file::write_atomic(&file, &json, true).map_err(read_err)
        }
        None => match std::fs::remove_file(&file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(read_err(e)),
            _ => Ok(()),
        },
    }
}

fn sanitize_path_entry(raw: &str) -> Result<String, Error> {
    let normalized = raw.trim().replace('\\', "/");
    let stripped = normalized
        .trim_start_matches("./")
        .trim_end_matches('/')
        .to_owned();
    if stripped.starts_with('-') || !is_repo_path(&stripped) {
        return Err(Error::Refused(format!("invalid partial-LFS path: {raw:?}")));
    }
    Ok(stripped)
}

fn sanitize_path_list(items: &[String]) -> Result<Vec<String>, Error> {
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let trimmed = item.trim();
        if trimmed.is_empty() {
            continue;
        }
        let clean = sanitize_path_entry(trimmed)?;
        if seen.insert(clean.clone()) {
            out.push(clean);
        }
    }
    Ok(out)
}

fn sanitize_state(state: &PartialState) -> Result<PartialState, Error> {
    Ok(PartialState {
        build_scenes: state.build_scenes,
        scenes: sanitize_path_list(&state.scenes)?,
        kept: sanitize_path_list(&state.kept)?,
        off: sanitize_path_list(&state.off)?,
        lean: sanitize_path_list(&state.lean)?,
        seen: state.seen.clone(),
    })
}

#[derive(Default)]
struct UnpushedPathsCache(Option<(u64, std::sync::Arc<BTreeSet<String>>)>);

fn unquote_yaml_scalar(raw: &str) -> String {
    let t = raw.trim();
    if (t.starts_with('"') && t.ends_with('"') && t.len() >= 2)
        || (t.starts_with('\'') && t.ends_with('\'') && t.len() >= 2)
    {
        if let Ok(docs) = yaml_rust2::YamlLoader::load_from_str(t)
            && let Some(yaml_rust2::Yaml::String(s)) = docs.first()
        {
            return s.clone();
        }
        return t[1..t.len() - 1].to_owned();
    }
    t.to_owned()
}

/// The scenes enabled in `ProjectSettings/EditorBuildSettings.asset`, as repo paths.
fn build_scenes(repo: &Repo, prefix: &str) -> Result<Vec<String>, Error> {
    let text = project_text(repo, "ProjectSettings/EditorBuildSettings.asset")?;
    let mut out = Vec::new();
    let mut enabled = false;
    for line in text.lines() {
        let t = line.trim_start().trim_start_matches("- ");
        if let Some(v) = t.strip_prefix("enabled:") {
            enabled = v.trim() == "1";
        } else if let Some(p) = t.strip_prefix("path:")
            && enabled
        {
            let p = unquote_yaml_scalar(p);
            if !p.is_empty() {
                out.push(format!("{prefix}{p}"));
            }
        }
    }
    Ok(out)
}

/// A file of the Unity project as text, empty when there is none.
fn project_text(repo: &Repo, path: &str) -> Result<String, Error> {
    let Some(project) = find_unity_root(repo.root()) else {
        return Ok(String::new());
    };
    let bytes = read_present(&project.join(path))?.unwrap_or_default();
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

const OPEN_SCENES: &str = "Library/LastSceneManagerSetup.txt";

/// The scenes Unity has open, as repo paths: Unity rewrites the file on every scene open.
fn open_scenes(repo: &Repo, prefix: &str) -> Result<Vec<String>, Error> {
    Ok(project_text(repo, OPEN_SCENES)?
        .lines()
        .filter_map(|l| {
            l.trim_start()
                .trim_start_matches("- ")
                .strip_prefix("path:")
        })
        .map(unquote_yaml_scalar)
        .filter(|p| !p.is_empty())
        .map(|p| format!("{prefix}{p}"))
        .collect())
}

/// The Unity project's folder inside the repo, as a path prefix (`""` or `"Game/"`).
fn project_prefix(repo: &Repo) -> Option<String> {
    crate::unity_scan::project_prefix(repo.root())
}

fn extension(path: &str) -> String {
    crate::unity_scan::extension_lower(path).unwrap_or_default()
}

fn is_mesh(path: &str) -> bool {
    MESH_EXTS.contains(&extension(path).as_str())
}

/// Whether Unity loads `path` without anything referencing it.
fn always_needed(path: &str, prefix: &str) -> bool {
    let Some(in_assets) = path
        .strip_prefix(prefix)
        .and_then(|p| p.strip_prefix("Assets/"))
    else {
        return true;
    };
    ALWAYS_EXTS.contains(&extension(path).as_str())
        || in_assets
            .split('/')
            .rev()
            .skip(1)
            .any(|dir| ALWAYS_DIRS.iter().any(|d| d.eq_ignore_ascii_case(dir)))
}

/// The pack `path` belongs to: the first folder under `EXTERNAL_PACKS`, `Plugins` or
/// `DEBUG`, else `Assets/X/Y` (fewer levels for a file higher up).
fn pack_of(path: &str, prefix: &str) -> String {
    let dirs: Vec<&str> = path.split('/').collect();
    let dirs = &dirs[..dirs.len() - 1];
    if let Some(i) = dirs
        .iter()
        .position(|d| PACK_PARENTS.iter().any(|p| p.eq_ignore_ascii_case(d)))
        && i + 1 < dirs.len()
    {
        return dirs[..=i + 1].join("/");
    }
    let depth = (prefix.split('/').filter(|s| !s.is_empty()).count() + 3).min(dirs.len());
    if depth == 0 {
        return "(top level)".into();
    }
    dirs[..depth].join("/")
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

/// Comma-joined pattern lists, each short enough for one command line.
fn pattern_chunks(patterns: impl Iterator<Item = String>) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for p in patterns {
        if !cur.is_empty() && cur.len() + p.len() + 1 > ARG_BUDGET {
            out.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push(',');
        }
        cur.push_str(&p);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// `path` as a git-lfs include pattern matching it: characters git-lfs would read as
/// wildcards or list separators become `?` (any one character), so the pattern may
/// match a sibling that differs only there, never miss the file.
fn pattern(path: &str) -> String {
    let n = path.chars().count();
    path.chars()
        .enumerate()
        .map(|(i, c)| match c {
            ',' | '*' | '?' | '[' | ']' | '\\' | '!' | '\r' | '\t' | '\n' => '?',
            '#' if i == 0 => '?',
            ' ' if i == 0 || i + 1 == n => '?',
            _ => c,
        })
        .collect()
}

/// The working copy's changed paths read from disk, for callers without a status at hand.
fn worktree_paths(repo: &Repo) -> Result<Vec<String>, Error> {
    Ok(repo.status()?.entries.into_iter().map(|e| e.path).collect())
}

/// `worktree` (the working copy's changed paths) and the paths in local commits no
/// remote has.
fn edited_paths(
    git: &GitCli,
    repo: &Repo,
    worktree: Vec<String>,
) -> Result<BTreeSet<String>, Error> {
    let mut out: BTreeSet<String> = worktree.into_iter().collect();
    // Without a remote, every commit would count as not pushed.
    let gix = repo.gix();
    if repo.primary_remote_url().is_some() && gix.head_commit().is_ok() {
        let key = repo.refs_key();
        let slot = repo.caches.get::<UnpushedPathsCache>();
        let cached = lock(&slot)
            .0
            .as_ref()
            .and_then(|(k, paths)| (*k == key).then(|| paths.clone()));
        let unpushed = match cached {
            Some(paths) => paths,
            None => {
                let log = git.run(
                    repo.root(),
                    &[
                        "log",
                        "--branches",
                        "--not",
                        "--remotes",
                        "--format=",
                        "--name-only",
                        "--no-renames",
                        "-m",
                        "-z",
                    ],
                    None,
                )?;
                let set = std::sync::Arc::new(
                    log.split('\0')
                        .filter(|p| !p.is_empty())
                        .map(str::to_owned)
                        .collect::<BTreeSet<_>>(),
                );
                lock(&slot).0 = Some((key, set.clone()));
                set
            }
        };
        out.extend(unpushed.iter().cloned());
    }
    Ok(out)
}

/// The LFS files `state` downloads in `repo`, and the plan's numbers. Downloads the
/// LFS-stored scenes and prefabs the walk reaches (into the store only), since their
/// references decide the rest.
///
/// # Errors
/// [`Error::Command`] when git-lfs fails, [`Error::Read`] on a read failure,
/// [`Error::Cancelled`] once `cancel` is set (a download under way is killed).
pub fn plan(
    git: &GitCli,
    repo: &Repo,
    state: &PartialState,
    cancel: &Cancel,
) -> Result<(LfsPlan, BTreeSet<String>), Error> {
    plan_with(git, repo, state, worktree_paths(repo)?, cancel)
}

/// As [`plan`], with the working copy's changed paths already read.
///
/// # Errors
/// As [`plan`].
pub fn plan_with(
    git: &GitCli,
    repo: &Repo,
    state: &PartialState,
    worktree: Vec<String>,
    cancel: &Cancel,
) -> Result<(LfsPlan, BTreeSet<String>), Error> {
    let files = lfs_files(git, repo)?;
    let lfs: HashMap<&str, u64> = files.iter().map(|f| (f.name.as_str(), f.size)).collect();
    let prefix = project_prefix(repo).unwrap_or_default();
    let build = build_scenes(repo, &prefix)?;
    let index = repo_guid_index(repo);
    let resolve = |g: &str| index.resolve_guid(g).map(|p| format!("{prefix}{p}"));
    let exists = |p: &str| repo.root().join(p).exists();
    let edited = edited_paths(git, repo, worktree)?;
    let open = open_scenes(repo, &prefix)?;

    let mut missing = Vec::new();
    let mut scenes: Vec<SceneShare> = Vec::new();
    let edited_scenes = edited
        .iter()
        .filter(|p| matches!(extension(p).as_str(), "unity" | "prefab"));
    let candidates = build
        .iter()
        .map(|s| (s, true))
        .chain(state.scenes.iter().map(|s| (s, false)))
        .chain(edited_scenes.map(|s| (s, false)))
        .chain(open.iter().map(|s| (s, false)));
    for (path, build) in candidates {
        if scenes.iter().any(|s| s.path == *path) {
            continue;
        }
        let chosen = state.scenes.contains(path) || edited.contains(path);
        let on = !state.off.contains(path) && if build { state.build_scenes } else { chosen };
        if !exists(path) {
            if on {
                missing.push(path.clone());
            }
            continue;
        }
        scenes.push(SceneShare {
            path: path.clone(),
            build,
            on,
            edited: edited.contains(path),
            open: open.contains(path),
            alone: Share::default(),
        });
    }

    let mut walk = Walk {
        git,
        repo,
        lfs: &lfs,
        cancel,
        resolve: &resolve,
        edges: HashMap::new(),
        tried: HashSet::new(),
        fetched: 0,
    };
    let reaches: Vec<BTreeSet<String>> = scenes
        .iter()
        .map(|s| walk.reach(vec![s.path.clone()]))
        .collect::<Result<_, _>>()?;
    let used: BTreeSet<&String> = scenes
        .iter()
        .zip(&reaches)
        .filter(|(s, _)| s.on)
        .flat_map(|(_, r)| r)
        .collect();

    // What Unity loads anyway, and what was kept or changed, pull in their own references too.
    for k in &state.kept {
        if !exists(k) && !lfs.keys().any(|p| under(p, k)) {
            missing.push(k.clone());
        }
    }
    let index_unity = index_unity_paths(repo)?;
    let tracked = &index_unity.referencing;
    let always_roots: Vec<String> = files
        .iter()
        .map(|f| f.name.as_str())
        .chain(tracked.iter().map(String::as_str))
        .filter(|p| always_needed(p, &prefix))
        .map(str::to_owned)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let always = walk.reach(always_roots)?;
    let kept_roots: Vec<String> = files
        .iter()
        .map(|f| f.name.as_str())
        .chain(tracked.iter().map(String::as_str))
        .filter(|p| edited.contains(*p) || state.kept.iter().any(|k| under(p, k)))
        .map(str::to_owned)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let kept = walk.reach(kept_roots)?;

    let mut on_counts: HashMap<&str, usize> = HashMap::new();
    for (s, reach) in scenes.iter().zip(&reaches).filter(|(s, _)| s.on) {
        let _ = s;
        for path in reach {
            *on_counts.entry(path.as_str()).or_default() += 1;
        }
    }
    for (i, scene) in scenes.iter_mut().enumerate() {
        for path in &reaches[i] {
            let Some(&bytes) = lfs.get(path.as_str()) else {
                continue;
            };
            let shared = on_counts.get(path.as_str()).copied().unwrap_or(0) > usize::from(scene.on)
                || always.contains(path)
                || kept.contains(path);
            if !shared {
                scene.alone.add(bytes);
            }
        }
    }

    let part_of = |path: &String| {
        if used.contains(path) {
            Part::Scenes
        } else if always.contains(path) {
            Part::Always
        } else if kept.contains(path) {
            Part::Kept
        } else if is_mesh(path) && !state.lean.iter().any(|l| under(path, l)) {
            Part::Shapes
        } else {
            Part::Cloud
        }
    };

    // Packs, largest first.
    let mut sizes: BTreeMap<String, u64> = BTreeMap::new();
    for f in &files {
        *sizes.entry(pack_of(&f.name, &prefix)).or_default() += f.size;
    }
    let mut order: Vec<(String, u64)> = sizes.into_iter().collect();
    order.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let at: HashMap<String, usize> = order
        .iter()
        .enumerate()
        .map(|(i, (p, _))| (p.clone(), i))
        .collect();
    let level = |pack: &str| {
        if state.kept.iter().any(|k| under(pack, k)) {
            Level::All
        } else if state.lean.iter().any(|l| l == pack) {
            Level::Lean
        } else {
            Level::Auto
        }
    };
    let mut packs: Vec<Pack> = order
        .into_iter()
        .map(|(path, _)| Pack {
            level: level(&path),
            total: Share::default(),
            parts: Parts::default(),
            on_disk: Share::default(),
            freeable: Share::default(),
            meshes: Share::default(),
            used_by: Vec::new(),
            new: !state.seen.is_empty() && !state.seen.contains(&path),
            sandbox: path
                .rsplit('/')
                .nth(1)
                .is_some_and(|d| d.eq_ignore_ascii_case("DEBUG")),
            prefabs: Vec::new(),
            path,
        })
        .collect();
    for (scene, reach) in scenes.iter().zip(&reaches).filter(|(s, _)| s.on) {
        for path in reach.iter().filter(|p| lfs.contains_key(p.as_str())) {
            let users = &mut packs[at[&pack_of(path, &prefix)]].used_by;
            if users.last() != Some(&scene.path) {
                users.push(scene.path.clone());
            }
        }
    }
    let (all_scenes, prefabs) = (index_unity.scenes, index_unity.prefabs);
    let mut per_pack: HashMap<usize, Vec<String>> = HashMap::new();
    for p in prefabs {
        if let Some(&i) = at.get(&pack_of(&p, &prefix)) {
            per_pack.entry(i).or_default().push(p);
        }
    }
    for (i, list) in per_pack {
        packs[i].prefabs = spread(list, PICTURES);
    }

    let plan_files: Vec<PlanFile> = files
        .iter()
        .map(|f| PlanFile {
            part: part_of(&f.name),
            // A changed file has its content here whatever git-lfs says.
            on_disk: f.checkout || edited.contains(&f.name),
            edited: edited.contains(&f.name),
            pack: at[&pack_of(&f.name, &prefix)],
            bytes: f.size,
            path: f.name.clone(),
        })
        .collect();
    let wanted = plan_files
        .iter()
        .filter(|f| f.part != Part::Cloud)
        .map(|f| f.path.clone())
        .collect();
    let mut p = LfsPlan {
        partial: load_state(repo)?.is_some(),
        state: state.clone(),
        build_scenes: build,
        all_scenes,
        total: Share::default(),
        parts: Parts::default(),
        on_disk: Share::default(),
        freeable: Share::default(),
        to_download: Share::default(),
        scenes,
        packs,
        files: plan_files,
        missing,
        fetched_to_read: walk.fetched,
        unity_open: unity_open(repo),
    };
    p.tally();
    Ok((p, wanted))
}

/// `n` items spread over sorted `list`: first, middle, last for three.
fn spread(mut list: Vec<String>, n: usize) -> Vec<String> {
    if n == 0 {
        return Vec::new();
    }
    list.sort_unstable();
    if list.len() <= n {
        return list;
    }
    if n == 1 {
        return vec![list.swap_remove(0)];
    }
    let last = list.len() - 1;
    (0..n).map(|i| list[i * last / (n - 1)].clone()).collect()
}

struct UnityIndexPaths {
    referencing: Vec<String>,
    scenes: Vec<String>,
    prefabs: Vec<String>,
}

fn index_unity_paths(repo: &Repo) -> Result<UnityIndexPaths, Error> {
    let index = repo.cached_index()?;
    let mut referencing = Vec::new();
    let mut scenes = Vec::new();
    let mut prefabs = Vec::new();
    for e in index.entries() {
        let path = e.path(&index).to_string();
        let ext = extension(&path);
        if !path.ends_with(".meta") && REFERENCING.contains(&ext.as_str()) {
            referencing.push(path.clone());
        }
        match ext.as_str() {
            "unity" => scenes.push(path),
            "prefab" => prefabs.push(path),
            _ => {}
        }
    }
    referencing.dedup();
    scenes.dedup();
    prefabs.dedup();
    Ok(UnityIndexPaths {
        referencing,
        scenes,
        prefabs,
    })
}

/// Whether `path` is `target` or inside folder `target`.
fn under(path: &str, target: &str) -> bool {
    let t = target.trim_end_matches('/');
    path == t || path.strip_prefix(t).is_some_and(|r| r.starts_with('/'))
}

/// The include patterns for `wanted`: a folder whose every LFS file is wanted becomes one
/// pattern (only below the top level, where a bare name would match at any depth).
fn include_patterns(wanted: &BTreeSet<String>, all: &[String]) -> Vec<String> {
    let mut per_dir: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    for path in all {
        let w = wanted.contains(path);
        let mut at = path.len();
        while let Some(i) = path[..at].rfind('/') {
            let e = per_dir.entry(&path[..i]).or_default();
            e.0 += 1;
            e.1 += usize::from(w);
            at = i;
        }
    }
    let whole = |dir: &str| per_dir.get(dir).is_some_and(|(n, w)| n == w) && dir.contains('/');
    let mut out = Vec::new();
    let mut taken: Vec<&str> = Vec::new();
    for path in wanted {
        let mut top = None;
        let mut at = path.len();
        while let Some(i) = path[..at].rfind('/') {
            if whole(&path[..i]) {
                top = Some(&path[..i]);
            }
            at = i;
        }
        match top {
            Some(dir) if taken.last() == Some(&dir) => {}
            Some(dir) => {
                taken.push(dir);
                out.push(pattern(dir));
            }
            None => out.push(pattern(path)),
        }
    }
    out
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
    let dehydrate: Vec<&PlanFile> = planned
        .files
        .iter()
        .filter(|f| f.on_disk && f.part == Part::Cloud)
        .collect();
    let ensure_unity_closed = || {
        if !dehydrate.is_empty() && unity_open(repo) {
            return Err(Error::Refused(format!(
                "close Unity first: {} downloaded files would turn back into pointers under it",
                dehydrate.len()
            )));
        }
        Ok(())
    };
    ensure_unity_closed()?;
    let prev_state = load_state(repo)?;
    let prev_include = read_present(&include_config_path(repo))?;
    alone(&mut || {
        save_state(repo, Some(&clean_state))?;
        want(git, repo, &planned, &wanted)
    })?;
    let free = || {
        ensure_unity_closed()?;
        to_pointers(git, repo, &dehydrate)
    };
    if let Err(err) = download(git, repo, Some(&wanted), alone, &free, on_progress, cancel) {
        let restored = alone(&mut || {
            save_state(repo, prev_state.as_ref())?;
            match &prev_include {
                Some(body) => restore_include_config(git, repo, body),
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

fn unity_open(repo: &Repo) -> bool {
    crate::unity::find_unity_root(repo.root()).is_some_and(|p| crate::unity::is_editor_open(&p))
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
        let oid_map: HashMap<String, String> = repo
            .caches
            .peek::<LfsListingCache>()
            .and_then(|slot| {
                lock(&slot).0.as_ref().map(|(_, list)| {
                    list.iter()
                        .map(|(n, oid, _)| (n.clone(), oid.clone()))
                        .collect()
                })
            })
            .unwrap_or_default();
        for f in &mut planned.files {
            if f.part != Part::Cloud && !f.on_disk {
                let oid = oid_map.get(&f.path).map_or("", String::as_str);
                let now_here = checked_out(repo, &f.path, oid, f.bytes) || f.edited;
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
    if let Some(project) = find_unity_root(repo.root()) {
        key.push('|');
        key.push_str(&stamp(&project.join(OPEN_SCENES)));
    }
    for path in edited_paths(git, repo, worktree)? {
        key.push('|');
        key.push_str(&path);
        key.push('@');
        key.push_str(&stamp(&repo.root().join(&path)));
    }
    Ok(key)
}

/// Writes the pointer back over each of `files` whose object is in the store and that
/// has no change, staged or not, then refreshes their index entries (same blob).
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
        std::fs::write(repo.root().join(&f.path), &pointer).map_err(read_err)?;
        done.push(f.path.clone());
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
    use super::listing::listing_key;
    use super::walk::{guids, readable, stream_guids};
    use super::*;
    use crate::lfs::lfs_object_path;

    #[test]
    fn reads_a_state_a_newer_gitgud_wrote() {
        let state: PartialState =
            serde_json::from_str(r#"{"buildScenes":true,"kept":["Assets/A"],"budget":3}"#).unwrap();
        assert!(state.build_scenes);
        assert_eq!(state.kept, ["Assets/A"]);
        assert!(state.lean.is_empty());
    }

    #[test]
    fn finds_guids_in_yaml_and_json() {
        let yaml =
            b"m_Script: {fileID: 11500000, guid: 0123456789abcdef0123456789abcdef, type: 3}\n";
        let json = br#"{"m_GUID": "fedcba9876543210fedcba9876543210", "guid":"0000000000000000000000000000000g"}"#;
        assert_eq!(guids(yaml), ["0123456789abcdef0123456789abcdef"]);
        assert_eq!(guids(json), ["fedcba9876543210fedcba9876543210"]);
        assert!(
            readable(b"%YAML 1.1\n")
                && readable(b"  {\"a\":1}")
                && readable(b"fileFormatVersion: 2")
        );
        assert!(!readable(b"\0\0\0\x16UnityFS"));
    }

    #[test]
    fn reads_a_scene_to_its_end_and_lists_each_guid_once() {
        use std::io::{Seek, SeekFrom, Write};
        let a = "guid: 0123456789abcdef0123456789abcdef\n";
        let b = "guid: fedcba9876543210fedcba9876543210\n";
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(format!("{a}{a}").as_bytes()).unwrap();
        file.seek(SeekFrom::Start(70 << 20)).unwrap();
        file.write_all(format!("{b}{a}").as_bytes()).unwrap();
        file.seek(SeekFrom::Start(0)).unwrap();
        assert_eq!(
            stream_guids(b"", file).unwrap(),
            [&a[6..38], &b[6..38]],
            "a reference past 64 MB is read too"
        );
    }

    #[test]
    fn patterns_never_miss_a_path() {
        assert_eq!(pattern("Assets/a b/c.png"), "Assets/a b/c.png");
        assert_eq!(pattern("Assets/x,y [1]*.png"), "Assets/x?y ?1??.png");
        assert_eq!(pattern("#notes.png"), "?notes.png");
        assert_eq!(pattern("Assets/a#b.png"), "Assets/a#b.png");
        assert_eq!(pattern("trailing "), "trailing?");
    }

    #[test]
    fn whole_folders_become_one_pattern_below_the_top_level() {
        let all: Vec<String> = [
            "Assets/A/1.png",
            "Assets/A/2.png",
            "Assets/A/B/3.png",
            "Assets/C/4.png",
            "Assets/C/5.png",
            "top.png",
        ]
        .map(String::from)
        .to_vec();
        let wanted: BTreeSet<String> = [
            "Assets/A/1.png",
            "Assets/A/2.png",
            "Assets/A/B/3.png",
            "Assets/C/4.png",
            "top.png",
        ]
        .map(String::from)
        .into();
        assert_eq!(
            include_patterns(&wanted, &all),
            ["Assets/A", "Assets/C/4.png", "top.png"]
        );
    }

    #[test]
    fn unity_always_loads_code_plugins_and_special_folders() {
        assert!(always_needed("Packages/x.tgz", ""));
        assert!(always_needed("Assets/Plugins/x64/opencv.dll", ""));
        assert!(always_needed("Assets/UI/Resources/Logo.png", ""));
        assert!(always_needed("Assets/Tools/Editor/Icon.png", ""));
        assert!(!always_needed("Assets/Plugins/Pack/Tex.png", ""));
        assert!(!always_needed("Assets/Resources.png", ""));
        assert!(
            always_needed("Assets/x.png", "Game/"),
            "outside the project"
        );
        assert!(!always_needed("Game/Assets/x.png", "Game/"));
    }

    #[test]
    fn a_pack_starts_below_a_known_parent_else_at_assets_x_y() {
        assert_eq!(
            pack_of("Assets/EXTERNAL_PACKS/BitGem/Tex/a.png", ""),
            "Assets/EXTERNAL_PACKS/BitGem"
        );
        assert_eq!(
            pack_of("Assets/Art/plugins/_Manufactory/a.fbx", ""),
            "Assets/Art/plugins/_Manufactory"
        );
        assert_eq!(
            pack_of("Assets/DEBUG/DEV_Lucas/Scenes/a.unity", ""),
            "Assets/DEBUG/DEV_Lucas"
        );
        assert_eq!(pack_of("Assets/Plugins/a.dll", ""), "Assets/Plugins");
        assert_eq!(
            pack_of("Assets/MissionZ1/Props/Barrels/a.png", ""),
            "Assets/MissionZ1/Props"
        );
        assert_eq!(
            pack_of("Game/Assets/MissionZ1/Props/a.png", "Game/"),
            "Game/Assets/MissionZ1/Props"
        );
        assert_eq!(pack_of("Assets/a.png", ""), "Assets");
        assert_eq!(pack_of("a.png", ""), "(top level)");
    }

    #[test]
    fn pictures_spread_over_the_pack() {
        let list: Vec<String> = ["e", "a", "c", "b", "d"].map(String::from).to_vec();
        assert_eq!(spread(list.clone(), 3), ["a", "c", "e"]);
        assert_eq!(spread(list.clone(), 1), ["a"]);
        assert!(spread(list, 0).is_empty());
        assert_eq!(spread(vec!["b".into(), "a".into()], 3), ["a", "b"]);
    }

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

    #[test]
    fn save_seen_appends_only_new_packs_and_skips_non_partial_repos() {
        let repo = crate::testing::TestRepo::init();
        repo.write("a.txt", "a\n").commit_all("init");
        let loaded = crate::repo::open(repo.path()).unwrap();

        assert!(!save_seen(&loaded, &["PackA".into()]).unwrap());
        save(&loaded, &PartialState::build()).unwrap();
        assert!(save_seen(&loaded, &["PackA".into(), "PackB".into()]).unwrap());
        assert!(!save_seen(&loaded, &["PackA".into()]).unwrap());
        assert_eq!(
            load_state(&loaded).unwrap().unwrap().seen,
            ["PackA", "PackB"]
        );
    }

    #[test]
    fn listing_key_ignores_non_lfs_edits_and_checked_out_verifies_hydrated_prefix() {
        let repo = crate::testing::TestRepo::init();
        let big_payload = vec![0x42u8; 8192];
        let small_payload = b"hello lfs world";
        let ptr = format!(
            "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize {}\n",
            "a".repeat(64),
            big_payload.len()
        );
        repo.write("plain.txt", "v1\n")
            .write("Assets/big.bin", &ptr)
            .commit_all("init");
        let r = crate::repo::open(repo.path()).unwrap();
        let k1 = listing_key(&r).unwrap();

        repo.write("plain.txt", "v2 modified\n");
        repo.git(&["add", "plain.txt"]);
        let k2 = listing_key(&r).unwrap();
        assert_eq!(k1, k2, "non-LFS staged edits should not bust listing_key");

        let oid_a = "b".repeat(64);
        let obj_path = lfs_object_path(&r, &oid_a);
        std::fs::create_dir_all(obj_path.parent().unwrap()).unwrap();
        std::fs::write(&obj_path, &big_payload).unwrap();
        std::fs::write(repo.path().join("Assets/big.bin"), &big_payload).unwrap();
        assert!(checked_out(
            &r,
            "Assets/big.bin",
            &oid_a,
            big_payload.len() as u64
        ));

        let mut wrong_big = vec![0x99u8; 8192];
        wrong_big[4095] = 0x00;
        std::fs::write(repo.path().join("Assets/big.bin"), &wrong_big).unwrap();
        assert!(!checked_out(
            &r,
            "Assets/big.bin",
            &oid_a,
            big_payload.len() as u64
        ));

        let oid_s = "c".repeat(64);
        let small_obj = lfs_object_path(&r, &oid_s);
        std::fs::create_dir_all(small_obj.parent().unwrap()).unwrap();
        std::fs::write(&small_obj, small_payload).unwrap();
        std::fs::write(repo.path().join("Assets/small.bin"), small_payload).unwrap();
        assert!(checked_out(
            &r,
            "Assets/small.bin",
            &oid_s,
            small_payload.len() as u64
        ));
        std::fs::write(repo.path().join("Assets/small.bin"), b"wrong small lfs").unwrap();
        assert!(!checked_out(
            &r,
            "Assets/small.bin",
            &oid_s,
            small_payload.len() as u64
        ));
    }
}
