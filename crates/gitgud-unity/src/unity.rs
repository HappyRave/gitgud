use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::cli::GitCli;
use crate::repo::{Error, Repo};
use crate::smart_merge::{
    find_yaml_merge_tools, has_unity_merge_attributes, read_smart_merge_driver,
};
pub use crate::unity_meta::{
    MetaIssue, MetaIssueKind, MetaPairMode, check_meta_issues, expand_meta_pairs,
    expand_meta_pairs_for, meta_twin,
};
pub use crate::unity_scan::{UNITY_YAML_EXTENSIONS, find_unity_root, meta_guid, read_meta_guid};

/// Unity environment status for an open repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct UnityInfo {
    pub is_unity: bool,
    pub project_root: Option<String>,
    pub editor_open: bool,
    pub editor_version: Option<String>,
    pub smart_merge_configured: bool,
    pub smart_merge_tool_path: Option<String>,
    pub detected_editors: Vec<String>,
}

/// Whether a running Unity Editor holds `Temp/UnityLockfile` inside `project`.
pub fn is_editor_open(project: &Path) -> bool {
    let lock = project.join("Temp/UnityLockfile");
    if !lock.exists() {
        return false;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        match fs::OpenOptions::new().read(true).share_mode(0).open(&lock) {
            Ok(_) => false,
            Err(e)
                if e.raw_os_error() == Some(32)
                    || e.kind() == std::io::ErrorKind::PermissionDenied =>
            {
                true
            }
            Err(_) => false,
        }
    }
    #[cfg(not(windows))]
    {
        if let Ok(f) = fs::File::open(&lock)
            && f.try_lock().is_err()
        {
            return true;
        }
        let Ok(mut sys) = sysinfo::System::new() else {
            return false;
        };
        sys.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
        sys.processes()
            .values()
            .any(|p| p.name().to_string_lossy().eq_ignore_ascii_case("unity"))
    }
}

/// Detects Unity project metadata, lockfile state, Hub `UnityYAMLMerge` tools, and Smart Merge config.
pub fn detect_unity(git: &GitCli, repo: &Repo) -> Result<UnityInfo, Error> {
    let root = repo.root();
    let Some(project) = find_unity_root(root) else {
        return Ok(UnityInfo {
            is_unity: false,
            project_root: None,
            editor_open: false,
            editor_version: None,
            smart_merge_configured: false,
            smart_merge_tool_path: None,
            detected_editors: Vec::new(),
        });
    };

    let editor_open = is_editor_open(&project);
    let editor_version = read_editor_version(&project);
    let detected_editors = find_yaml_merge_tools(editor_version.as_deref());
    let configured_driver = read_smart_merge_driver(git, root)?;
    let smart_merge_configured = configured_driver.is_some() && has_unity_merge_attributes(repo);

    Ok(UnityInfo {
        is_unity: true,
        project_root: Some(project.to_string_lossy().into_owned()),
        editor_open,
        editor_version,
        smart_merge_configured,
        smart_merge_tool_path: configured_driver.or_else(|| detected_editors.first().cloned()),
        detected_editors,
    })
}

/// Checks whether a git ref/range rewrites files under `Assets/` (for open-editor warning).
///
/// # Errors
/// [`Error::Command`] when `git diff` fails.
pub fn range_touches_assets(git: &GitCli, root: &Path, range: &str) -> Result<bool, Error> {
    let out = git.run(
        root,
        &["diff", "--name-only", "--no-renames", "-z", range],
        None,
    )?;
    Ok(out
        .split('\0')
        .filter(|p| !p.is_empty())
        .any(|p| p == "Assets" || p.starts_with("Assets/") || p.contains("/Assets/")))
}

fn read_editor_version(project: &Path) -> Option<String> {
    let txt = fs::read_to_string(project.join("ProjectSettings/ProjectVersion.txt")).ok()?;
    for line in txt.lines() {
        if let Some(rest) = line.strip_prefix("m_EditorVersion:") {
            let v = rest.trim();
            if !v.is_empty() {
                return Some(v.to_owned());
            }
        }
    }
    None
}
