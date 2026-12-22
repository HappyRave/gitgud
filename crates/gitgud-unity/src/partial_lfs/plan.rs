use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use serde::Serialize;

use super::edits::{edited_paths, worktree_paths};
use super::listing::{LfsFile, lfs_files};
use super::project::{
    TrackedAssets, always_needed, build_scenes, extension, is_mesh, open_scenes, pack_of,
    tracked_assets, unity_open,
};
use super::state::{PartialState, load_state};
use super::walk::Walk;
use crate::cli::GitCli;
use crate::repo::{Error, Repo};
use crate::task::Cancel;
use crate::unity_scan::project_prefix;
use crate::unity_yaml::repo_guid_index;

/// Prefabs named per pack for its pictures.
const PICTURES: usize = 3;

/// Bytes and files of one share of the LFS content.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Share {
    pub bytes: u64,
    pub files: usize,
}

impl Share {
    pub(super) fn add(&mut self, bytes: u64) {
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
    /// Its model files that aren't wanted: what Auto adds to a lean pack.
    pub cloud_meshes: Share,
    /// Followed scenes that use something in it.
    pub used_by: Vec<String>,
    /// Not seen in the dialog before.
    pub new: bool,
    /// Under a `DEBUG` folder: someone's sandbox.
    pub sandbox: bool,
    /// Up to three of its prefabs, for the card's pictures.
    pub prefabs: Vec<String>,
}

impl Pack {
    fn new(path: String, state: &PartialState) -> Self {
        let level = if state.kept.iter().any(|k| under(&path, k)) {
            Level::All
        } else if state.lean.contains(&path) {
            Level::Lean
        } else {
            Level::Auto
        };
        Self {
            level,
            total: Share::default(),
            parts: Parts::default(),
            on_disk: Share::default(),
            freeable: Share::default(),
            cloud_meshes: Share::default(),
            used_by: Vec::new(),
            new: !state.seen.is_empty() && !state.seen.contains(&path),
            sandbox: path
                .rsplit('/')
                .nth(1)
                .is_some_and(|d| d.eq_ignore_ascii_case("DEBUG")),
            prefabs: Vec::new(),
            path,
        }
    }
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
    pub(super) fn tally(&mut self) {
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
            p.cloud_meshes = Share::default();
        }
        for f in &self.files {
            let pack = &mut self.packs[f.pack];
            self.total.add(f.bytes);
            pack.total.add(f.bytes);
            self.parts.add(f.part, f.bytes);
            pack.parts.add(f.part, f.bytes);
            if f.part == Part::Cloud && is_mesh(&f.path) {
                pack.cloud_meshes.add(f.bytes);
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
    let prefix = project_prefix(repo.root()).unwrap_or_default();
    let build = build_scenes(repo, &prefix)?;
    let index = repo_guid_index(repo);
    let resolve = |g: &str| index.resolve_guid(g).map(|p| format!("{prefix}{p}"));
    let edited = edited_paths(git, repo, worktree)?;
    let open = open_scenes(repo, &prefix)?;
    let (mut scenes, mut missing) = scene_chips(repo, state, &build, &edited, &open);
    missing.extend(
        state
            .kept
            .iter()
            .filter(|k| !repo.root().join(k).exists() && !lfs.keys().any(|p| under(p, k)))
            .cloned(),
    );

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
    let TrackedAssets {
        referencing,
        scenes: all_scenes,
        prefabs,
    } = tracked_assets(repo)?;
    let always = walk.reach(roots(&files, &referencing, |p| always_needed(p, &prefix)))?;
    let kept = walk.reach(roots(&files, &referencing, |p| {
        edited.contains(p) || state.kept.iter().any(|k| under(p, k))
    }))?;
    count_alone(&mut scenes, &reaches, &lfs, |p| {
        always.contains(p) || kept.contains(p)
    });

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

    let mut packs = packs_by_size(&files, &prefix, state);
    let at: HashMap<String, usize> = packs
        .iter()
        .enumerate()
        .map(|(i, p)| (p.path.clone(), i))
        .collect();
    for (scene, reach) in scenes.iter().zip(&reaches).filter(|(s, _)| s.on) {
        for path in reach.iter().filter(|p| lfs.contains_key(p.as_str())) {
            let users = &mut packs[at[&pack_of(path, &prefix)]].used_by;
            if users.last() != Some(&scene.path) {
                users.push(scene.path.clone());
            }
        }
    }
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

/// The scenes the dialog shows, build scenes first, and the followed ones the repo lacks.
fn scene_chips(
    repo: &Repo,
    state: &PartialState,
    build: &[String],
    edited: &BTreeSet<String>,
    open: &[String],
) -> (Vec<SceneShare>, Vec<String>) {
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
        if !repo.root().join(path).exists() {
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
    (scenes, missing)
}

/// The LFS files and tracked assets `pick` takes, each once, to walk from.
fn roots(files: &[LfsFile], referencing: &[String], pick: impl Fn(&str) -> bool) -> Vec<String> {
    files
        .iter()
        .map(|f| f.name.as_str())
        .chain(referencing.iter().map(String::as_str))
        .filter(|p| pick(p))
        .map(str::to_owned)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// Fills each scene's `alone`: the LFS files it reaches that no other followed scene
/// does, and that aren't wanted `anyway`.
fn count_alone(
    scenes: &mut [SceneShare],
    reaches: &[BTreeSet<String>],
    lfs: &HashMap<&str, u64>,
    anyway: impl Fn(&str) -> bool,
) {
    let mut on_counts: HashMap<&str, usize> = HashMap::new();
    for (_, reach) in scenes.iter().zip(reaches).filter(|(s, _)| s.on) {
        for path in reach {
            *on_counts.entry(path.as_str()).or_default() += 1;
        }
    }
    for (scene, reach) in scenes.iter_mut().zip(reaches) {
        for path in reach {
            let Some(&bytes) = lfs.get(path.as_str()) else {
                continue;
            };
            let followed = on_counts.get(path.as_str()).copied().unwrap_or(0);
            if followed <= usize::from(scene.on) && !anyway(path) {
                scene.alone.add(bytes);
            }
        }
    }
}

/// The packs `files` belong to, largest first, their numbers still empty.
fn packs_by_size(files: &[LfsFile], prefix: &str, state: &PartialState) -> Vec<Pack> {
    let mut sizes: BTreeMap<String, u64> = BTreeMap::new();
    for f in files {
        *sizes.entry(pack_of(&f.name, prefix)).or_default() += f.size;
    }
    let mut order: Vec<(String, u64)> = sizes.into_iter().collect();
    order.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    order
        .into_iter()
        .map(|(path, _)| Pack::new(path, state))
        .collect()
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

/// Whether `path` is `target` or inside folder `target`.
pub(super) fn under(path: &str, target: &str) -> bool {
    let t = target.trim_end_matches('/');
    path == t || path.strip_prefix(t).is_some_and(|r| r.starts_with('/'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_spread_over_the_pack() {
        let list: Vec<String> = ["e", "a", "c", "b", "d"].map(String::from).to_vec();
        assert_eq!(spread(list.clone(), 3), ["a", "c", "e"]);
        assert_eq!(spread(list.clone(), 1), ["a"]);
        assert!(spread(list, 0).is_empty());
        assert_eq!(spread(vec!["b".into(), "a".into()], 3), ["a", "b"]);
    }
}
