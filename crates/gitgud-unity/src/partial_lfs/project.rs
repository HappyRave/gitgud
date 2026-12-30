use std::path::PathBuf;

use super::walk::REFERENCING;
use crate::paths::extension_lower;
use crate::paths::read_present;
use crate::repo::{Error, Repo};
use crate::unity::{find_unity_root, is_editor_open};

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
    let body = strip_unity_doc_header(&text);
    let Ok(loader) = crate::yaml_load::load_yaml(body) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for doc in loader.documents() {
        let Some(entries) = doc["EditorBuildSettings"]["m_Scenes"].as_vec() else {
            continue;
        };
        for entry in entries {
            let enabled =
                entry["enabled"].as_i64() == Some(1) || entry["enabled"].as_bool() == Some(true);
            if enabled
                && let Some(p) = entry["path"].as_str()
                && !p.is_empty()
            {
                out.push(format!("{prefix}{p}"));
            }
        }
    }
    Ok(out)
}

/// The scenes Unity has open, as repo paths.
pub(super) fn open_scenes(repo: &Repo, prefix: &str) -> Result<Vec<String>, Error> {
    let text = project_text(repo, OPEN_SCENES)?;
    let Ok(loader) = crate::yaml_load::load_yaml(strip_unity_doc_header(&text)) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for doc in loader.documents() {
        let Some(entries) = doc["sceneSetups"].as_vec() else {
            continue;
        };
        for entry in entries {
            if let Some(p) = entry["path"].as_str()
                && !p.is_empty()
            {
                out.push(format!("{prefix}{p}"));
            }
        }
    }
    Ok(out)
}

fn strip_unity_doc_header(text: &str) -> &str {
    crate::yaml_text::split_unity_docs(text)
        .into_iter()
        .next()
        .map_or(text, |raw| &text[raw.body_range])
}

/// A file of the Unity project as text, empty when there is none.
fn project_text(repo: &Repo, path: &str) -> Result<String, Error> {
    let Some(project) = find_unity_root(repo.root()) else {
        return Ok(String::new());
    };
    let bytes = read_present(&project.join(path))?.unwrap_or_default();
    Ok(String::from_utf8_lossy(&bytes).into_owned())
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
