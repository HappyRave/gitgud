use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

/// File extensions handled by UnityYAMLMerge.
pub const UNITY_YAML_EXTENSIONS: [&str; 7] = [
    "unity",
    "prefab",
    "asset",
    "mat",
    "anim",
    "controller",
    "overrideController",
];

/// Returns `true` when `path` has a Unity YAML extension (`.prefab`, `.unity`, `.asset`, etc.).
#[must_use]
pub fn is_unity_yaml_path(path: &str) -> bool {
    let ext = Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("");
    UNITY_YAML_EXTENSIONS
        .iter()
        .any(|u| u.eq_ignore_ascii_case(ext))
}

/// Finds the Unity project folder inside `repo_root` (either `repo_root` or one level down).
#[must_use]
pub fn find_unity_root(repo_root: &Path) -> Option<PathBuf> {
    if repo_root
        .join("ProjectSettings/ProjectVersion.txt")
        .is_file()
    {
        return Some(repo_root.to_path_buf());
    }
    let entries = fs::read_dir(repo_root).ok()?;
    for entry in entries.flatten() {
        if entry.file_name() == ".git" {
            continue;
        }
        let p = entry.path();
        if p.is_dir() && p.join("ProjectSettings/ProjectVersion.txt").is_file() {
            return Some(p);
        }
    }
    None
}

/// Repo-relative prefix for the Unity project folder: `""` at root, or `"SubDir/"`.
#[must_use]
pub fn project_prefix(repo_root: &Path) -> Option<String> {
    let project = find_unity_root(repo_root)?;
    let rel = project.strip_prefix(repo_root).ok()?;
    if rel.as_os_str().is_empty() {
        Some(String::new())
    } else {
        Some(format!("{}/", rel.to_string_lossy().replace('\\', "/")))
    }
}

/// Lowercased file extension without the leading dot.
#[must_use]
pub fn extension_lower(path: &str) -> Option<String> {
    Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
}

pub fn read_meta_guid(path: &Path) -> Option<String> {
    // The guid is on the second line; the rest of a `.meta` can be long.
    let mut head = Vec::with_capacity(1024);
    fs::File::open(path)
        .ok()?
        .take(1024)
        .read_to_end(&mut head)
        .ok()?;
    meta_guid(&String::from_utf8_lossy(&head))
}

/// The GUID of a `.meta` file's text: its `guid:` line among the first lines,
/// 32 hex digits, lowercased. The one reading of it for the work tree's index
/// and for any version's files, so both agree on an odd `.meta`.
pub fn meta_guid(text: &str) -> Option<String> {
    text.lines().take(12).find_map(|line| {
        let g = line
            .trim()
            .strip_prefix("guid:")?
            .trim()
            .to_ascii_lowercase();
        (g.len() == 32 && g.bytes().all(|b| b.is_ascii_hexdigit())).then_some(g)
    })
}

pub fn parse_doc_header(line: &str) -> Option<(u32, String, bool)> {
    let rest = line.strip_prefix("--- !u!")?;
    let (cls_s, after_cls) = rest.split_once('&')?;
    let class_id = cls_s.trim().parse::<u32>().ok()?;
    let mut parts = after_cls.split_whitespace();
    let file_id = parts.next()?.to_owned();
    let stripped = parts.any(|p| p == "stripped");
    Some((class_id, file_id, stripped))
}
