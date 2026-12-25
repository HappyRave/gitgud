use std::path::PathBuf;

use super::walk::REFERENCING;
use crate::paths::read_present;
use crate::repo::{Error, Repo};
use crate::unity::{find_unity_root, is_editor_open};
use crate::unity_scan::extension_lower;

const OPEN_SCENES: &str = "Library/LastSceneManagerSetup.txt";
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

/// Whether Unity has the repo's project open.
pub(super) fn unity_open(repo: &Repo) -> bool {
    find_unity_root(repo.root()).is_some_and(|p| is_editor_open(&p))
}

/// The file Unity rewrites on every scene open; `None` outside a Unity project.
pub(super) fn open_scenes_file(repo: &Repo) -> Option<PathBuf> {
    find_unity_root(repo.root()).map(|project| project.join(OPEN_SCENES))
}

/// The scenes enabled in `ProjectSettings/EditorBuildSettings.asset`, as repo paths.
pub(super) fn build_scenes(repo: &Repo, prefix: &str) -> Result<Vec<String>, Error> {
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

/// The scenes Unity has open, as repo paths.
pub(super) fn open_scenes(repo: &Repo, prefix: &str) -> Result<Vec<String>, Error> {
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

/// A file of the Unity project as text, empty when there is none.
fn project_text(repo: &Repo, path: &str) -> Result<String, Error> {
    let Some(project) = find_unity_root(repo.root()) else {
        return Ok(String::new());
    };
    let bytes = read_present(&project.join(path))?.unwrap_or_default();
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn unquote_yaml_scalar(raw: &str) -> String {
    let t = raw.trim();
    if (t.starts_with('"') && t.ends_with('"') && t.len() >= 2)
        || (t.starts_with('\'') && t.ends_with('\'') && t.len() >= 2)
    {
        if let Ok(parsed) = crate::yaml_load::load_yaml(t)
            && let Some(yaml_rust2::Yaml::String(s)) = parsed.documents().first()
        {
            return s.clone();
        }
        return t[1..t.len() - 1].to_owned();
    }
    t.to_owned()
}

/// The tracked paths a plan reads references from or offers to follow.
pub(super) struct TrackedAssets {
    pub(super) referencing: Vec<String>,
    pub(super) scenes: Vec<String>,
    pub(super) prefabs: Vec<String>,
}

pub(super) fn tracked_assets(repo: &Repo) -> Result<TrackedAssets, Error> {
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
    Ok(TrackedAssets {
        referencing,
        scenes,
        prefabs,
    })
}

pub(super) fn extension(path: &str) -> String {
    extension_lower(path).unwrap_or_default()
}

pub(super) fn is_mesh(path: &str) -> bool {
    MESH_EXTS.contains(&extension(path).as_str())
}

/// Whether Unity loads `path` without anything referencing it.
pub(super) fn always_needed(path: &str, prefix: &str) -> bool {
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
pub(super) fn pack_of(path: &str, prefix: &str) -> String {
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
