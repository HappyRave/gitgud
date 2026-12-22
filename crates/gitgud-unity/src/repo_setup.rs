use std::fs;

use serde::Serialize;

use crate::ignore::{GITIGNORE, append_lines};
use crate::paths::read_present;
use crate::repo::{Error, Repo};
use crate::unity_scan::find_unity_root;

const GITIGNORE_REQUIRED: [(&str, &str); 5] = [
    ("library", "/[Ll]ibrary/"),
    ("temp", "/[Tt]emp/"),
    ("obj", "/[Oo]bj/"),
    ("logs", "/[Ll]ogs/"),
    ("usersettings", "/[Uu]ser[Ss]ettings/"),
];

const GITATTRIBUTES_REQUIRED: [(&str, &str); 4] = [
    ("*.unity", "*.unity text"),
    ("*.prefab", "*.prefab text"),
    ("*.asset", "*.asset text"),
    ("*.png", "*.png filter=lfs diff=lfs merge=lfs -text"),
];

/// Unity repository hygiene summary (`.gitignore`, `.gitattributes`, `Force Text`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct UnityRepoSetupStatus {
    pub is_unity: bool,
    pub has_gitignore: bool,
    pub gitignore_missing: Vec<String>,
    pub has_gitattributes: bool,
    pub gitattributes_missing: Vec<String>,
    pub force_text_ok: bool,
    pub serialization_mode: Option<i32>,
}

/// Checks `.gitignore`, `.gitattributes`, and `EditorSettings.asset` serialization mode for a Unity repo.
///
/// # Errors
/// [`Error::Read`] if existing project config files fail unexpectedly on I/O.
pub fn unity_repo_setup_status(repo: &Repo) -> Result<UnityRepoSetupStatus, Error> {
    let root = repo.root();
    let Some(project) = find_unity_root(root) else {
        return Ok(UnityRepoSetupStatus {
            is_unity: false,
            has_gitignore: false,
            gitignore_missing: Vec::new(),
            has_gitattributes: false,
            gitattributes_missing: Vec::new(),
            force_text_ok: false,
            serialization_mode: None,
        });
    };

    let gitignore = read_present(&root.join(GITIGNORE))?;
    let has_gitignore = gitignore.is_some();
    let gitignore_body =
        String::from_utf8_lossy(&gitignore.unwrap_or_default()).to_ascii_lowercase();
    let gitignore_missing = GITIGNORE_REQUIRED
        .iter()
        .filter(|(needle, _)| !gitignore_has_folder(&gitignore_body, needle))
        .map(|(_, line)| (*line).to_owned())
        .collect();

    let gitattributes = read_present(&root.join(".gitattributes"))?;
    let has_gitattributes = gitattributes.is_some();
    let gitattrs_body =
        String::from_utf8_lossy(&gitattributes.unwrap_or_default()).to_ascii_lowercase();
    let gitattributes_missing = GITATTRIBUTES_REQUIRED
        .iter()
        .filter(|(pattern, _)| {
            !gitattrs_body
                .lines()
                .any(|l| l.split_whitespace().next() == Some(pattern))
        })
        .map(|(_, line)| (*line).to_owned())
        .collect();

    let editor_settings = project.join("ProjectSettings/EditorSettings.asset");
    let serialization_mode = fs::read_to_string(&editor_settings)
        .ok()
        .and_then(|s| parse_serialization_mode(&s));
    let force_text_ok = serialization_mode == Some(2);

    Ok(UnityRepoSetupStatus {
        is_unity: true,
        has_gitignore,
        gitignore_missing,
        has_gitattributes,
        gitattributes_missing,
        force_text_ok,
        serialization_mode,
    })
}

/// Appends missing Unity `.gitignore` and/or `.gitattributes` entries without touching existing lines.
///
/// # Errors
/// [`Error::Read`] on filesystem write error.
pub fn apply_unity_repo_setup(
    repo: &Repo,
    write_gitignore: bool,
    write_gitattributes: bool,
) -> Result<UnityRepoSetupStatus, Error> {
    let status = unity_repo_setup_status(repo)?;
    if !status.is_unity {
        return Ok(status);
    }
    let root = repo.root();
    if write_gitignore && !status.gitignore_missing.is_empty() {
        append_lines(&root.join(GITIGNORE), &status.gitignore_missing)?;
    }
    if write_gitattributes && !status.gitattributes_missing.is_empty() {
        append_lines(&root.join(".gitattributes"), &status.gitattributes_missing)?;
    }
    unity_repo_setup_status(repo)
}

fn gitignore_has_folder(lower_body: &str, folder_lower: &str) -> bool {
    let bracketed = match folder_lower {
        "library" => "[ll]ibrary",
        "temp" => "[tt]emp",
        "obj" => "[oo]bj",
        "logs" => "[ll]ogs",
        "usersettings" => "[uu]ser[ss]ettings",
        _ => folder_lower,
    };
    lower_body.lines().any(|raw| {
        let l = raw.trim().trim_start_matches('/').trim_end_matches('/');
        !l.starts_with('#') && (l == folder_lower || l == bracketed)
    })
}

fn parse_serialization_mode(text: &str) -> Option<i32> {
    for raw in text.lines() {
        let l = raw.trim();
        if let Some(rest) = l.strip_prefix("m_SerializationMode:") {
            return rest.trim().parse::<i32>().ok();
        }
    }
    None
}
