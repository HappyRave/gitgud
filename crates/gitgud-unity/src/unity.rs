use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::cli::GitCli;
pub use crate::merge::{AutoMergedItem, UnityMergeFile, VerifyItem};
use crate::repo::{Error, Repo, read_err};
pub use crate::unity_meta::{
    MetaIssue, MetaIssueKind, MetaPairMode, check_meta_issues, expand_meta_pairs,
    expand_meta_pairs_for, meta_twin,
};
pub use crate::unity_scan::{UNITY_YAML_EXTENSIONS, find_unity_root, meta_guid, read_meta_guid};

const SMART_MERGE_DRIVER: &str = "unityyamlmerge";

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
        let mut sys = sysinfo::System::new();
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
    let attr_configured = has_unity_merge_attributes(repo);
    let smart_merge_configured = configured_driver.is_some() && attr_configured;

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

/// Configures Unity Smart Merge in local `.git/config` and `.git/info/attributes` only
/// (never editing tracked `.gitattributes`).
///
/// # Errors
/// [`Error::Refused`] if no `UnityYAMLMerge` binary was found or supplied.
pub fn configure_smart_merge(
    git: &GitCli,
    repo: &Repo,
    explicit_tool_path: Option<&str>,
) -> Result<UnityInfo, Error> {
    let info = detect_unity(git, repo)?;
    let tool = explicit_tool_path
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| info.detected_editors.first().cloned())
        .ok_or_else(|| {
            Error::Refused(
                "UnityYAMLMerge executable was not found in Unity Hub folders; choose its path manually"
                    .into(),
            )
        })?;
    if !Path::new(&tool).is_file() {
        return Err(Error::Refused(format!(
            "UnityYAMLMerge executable does not exist at {tool}"
        )));
    }

    let root = repo.root();
    let normalized = tool.replace('\\', "/");
    let driver = format!("\"{normalized}\" merge -p %O %B %A %A --force --fallback none");
    git.run(
        root,
        &[
            "config",
            "--local",
            "merge.unityyamlmerge.name",
            "Unity SmartMerge",
        ],
        None,
    )?;
    git.run(
        root,
        &["config", "--local", "merge.unityyamlmerge.driver", &driver],
        None,
    )?;
    git.run(
        root,
        &[
            "config",
            "--local",
            "merge.unityyamlmerge.trustExitCode",
            "false",
        ],
        None,
    )?;

    let info_dir = repo.git_dir().join("info");
    fs::create_dir_all(&info_dir).map_err(read_err)?;
    let attr_file = info_dir.join("attributes");
    let existing = fs::read_to_string(&attr_file).unwrap_or_default();
    let mut lines: Vec<String> = existing.lines().map(str::to_owned).collect();
    let mut changed = false;
    for ext in UNITY_YAML_EXTENSIONS {
        let rule = format!("*.{ext} merge={SMART_MERGE_DRIVER}");
        if !lines.iter().any(|l| l.trim() == rule) {
            lines.push(rule);
            changed = true;
        }
    }
    if changed || !attr_file.exists() {
        let mut body = lines.join("\n");
        if !body.is_empty() {
            body.push('\n');
        }
        fs::write(&attr_file, body).map_err(read_err)?;
    }

    detect_unity(git, repo)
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

/// Runs the configured Unity Smart Merge driver over unresolved Unity YAML conflicts,
/// recording per-property verification items into `.git/gitgud/merge.json`.
///
/// # Errors
/// [`Error::Refused`] if no merge is in progress, or [`Error::Read`] / [`Error::Command`].
pub fn remerge_unity_files(repo: &Repo, git: &GitCli) -> Result<usize, Error> {
    repo.remerge_unity_files_with(|path, base, ours, theirs| {
        run_smart_merge_on_conflict(git, repo, path, base, ours, theirs)
    })
}

/// Runs configured Unity Smart Merge driver against `(base, ours, theirs)` into worktree `path`
/// and compares properties when Smart Merge succeeds.
pub fn run_smart_merge_on_conflict(
    git: &GitCli,
    repo: &Repo,
    path: &str,
    base: &[u8],
    ours: &[u8],
    theirs: &[u8],
) -> Result<Option<UnityMergeFile>, Error> {
    let Some(driver) = read_smart_merge_driver(git, repo.root())? else {
        return Ok(None);
    };
    let resolve = |bytes: &[u8]| -> Result<Option<Vec<u8>>, Error> {
        let Some((oid, _)) = crate::lfs::parse_lfs_pointer(bytes) else {
            return Ok(Some(bytes.to_vec()));
        };
        if !crate::lfs::lfs_is_hydrated(repo, &oid) {
            return Ok(None);
        }
        Ok(Some(
            fs::read(crate::lfs::lfs_object_path(repo, &oid)).map_err(read_err)?,
        ))
    };
    let (Some(base), Some(ours), Some(theirs)) = (resolve(base)?, resolve(ours)?, resolve(theirs)?)
    else {
        return Ok(None);
    };
    let dir = tempfile::tempdir().map_err(read_err)?;
    let p_base = dir.path().join("base");
    let p_theirs = dir.path().join("theirs");
    let p_merged = dir.path().join("merged");
    fs::write(&p_base, &base).map_err(read_err)?;
    fs::write(&p_theirs, &theirs).map_err(read_err)?;
    fs::write(&p_merged, &ours).map_err(read_err)?;

    let ok = invoke_merge_driver(&driver, repo.root(), &p_base, &p_merged, &p_theirs)?;
    if !ok {
        return Ok(None);
    }
    let merged_bytes = fs::read(&p_merged).map_err(read_err)?;
    let base_s = String::from_utf8_lossy(&base);
    let ours_s = String::from_utf8_lossy(&ours);
    let theirs_s = String::from_utf8_lossy(&theirs);
    let merged_s = String::from_utf8_lossy(&merged_bytes);
    if merged_s.contains("<<<<<<<") || merged_s.contains(">>>>>>>") {
        return Ok(None);
    }

    fs::write(repo.root().join(path), &merged_bytes).map_err(read_err)?;
    git.run(
        repo.root(),
        &["--literal-pathspecs", "add", "--", path],
        None,
    )?;

    Ok(Some(compare_unity_merge(
        path, &base_s, &ours_s, &theirs_s, &merged_s,
    )))
}

/// Compares `base`, `ours`, `theirs`, and `merged` Unity YAML objects at property granularity
/// for v1.0 Smart Merge verification.
#[must_use]
pub fn compare_unity_merge(
    path: &str,
    base: &str,
    ours: &str,
    theirs: &str,
    merged: &str,
) -> UnityMergeFile {
    let b_docs = parse_unity_docs(base);
    let o_docs = parse_unity_docs(ours);
    let t_docs = parse_unity_docs(theirs);
    let m_docs = parse_unity_docs(merged);

    let mut all_ids: BTreeSet<String> = BTreeSet::new();
    all_ids.extend(b_docs.keys().cloned());
    all_ids.extend(o_docs.keys().cloned());
    all_ids.extend(t_docs.keys().cloned());
    all_ids.extend(m_docs.keys().cloned());

    let mut verify = Vec::new();
    let mut auto_merged = Vec::new();

    for file_id in all_ids {
        let b = b_docs.get(&file_id);
        let o = o_docs.get(&file_id);
        let t = t_docs.get(&file_id);
        let m = m_docs.get(&file_id);

        let object_name = m
            .or(o)
            .or(t)
            .or(b)
            .map(|d| d.display_name.clone())
            .unwrap_or_else(|| format!("&{file_id}"));

        let mut props: BTreeSet<String> = BTreeSet::new();
        for doc in [b, o, t, m].into_iter().flatten() {
            props.extend(doc.props.keys().cloned());
        }

        for prop in props {
            let bv = b.and_then(|d| d.props.get(&prop)).cloned();
            let ov = o.and_then(|d| d.props.get(&prop)).cloned();
            let tv = t.and_then(|d| d.props.get(&prop)).cloned();
            let mv = m.and_then(|d| d.props.get(&prop)).cloned();

            if bv == ov && bv == tv && bv == mv {
                continue;
            }
            if ov != bv && tv == bv && mv == ov {
                auto_merged.push(AutoMergedItem {
                    file_id: file_id.clone(),
                    object_name: object_name.clone(),
                    property: prop,
                    side: "yours".into(),
                    value: mv,
                });
            } else if tv != bv && ov == bv && mv == tv {
                auto_merged.push(AutoMergedItem {
                    file_id: file_id.clone(),
                    object_name: object_name.clone(),
                    property: prop,
                    side: "theirs".into(),
                    value: mv,
                });
            } else {
                verify.push(VerifyItem {
                    file_id: file_id.clone(),
                    object_name: object_name.clone(),
                    property: prop,
                    base: bv,
                    ours: ov,
                    theirs: tv,
                    merged: mv,
                    confirmed: false,
                });
            }
        }
    }

    UnityMergeFile {
        path: path.to_owned(),
        verify,
        auto_merged,
    }
}

#[derive(Debug)]
struct UnityDoc {
    display_name: String,
    props: BTreeMap<String, String>,
}

/// Each document's flat properties, as the structure diff reads them (list
/// items indexed, overrides keyed by target), named for the verify list.
fn parse_unity_docs(text: &str) -> BTreeMap<String, UnityDoc> {
    crate::unity_yaml::UnityScene::parse(text)
        .docs
        .into_iter()
        .map(|(id, doc)| {
            let display_name = match (doc.root_type.is_empty(), doc.name_hint) {
                (false, Some(n)) => format!("{} ({n})", doc.root_type),
                (false, None) => format!("{} (&{id})", doc.root_type),
                (true, Some(n)) => format!("{n} (&{id})"),
                (true, None) => format!("&{id}"),
            };
            let props = doc
                .props
                .into_iter()
                .map(|(key, prop)| (key, prop.value))
                .collect();
            (
                id,
                UnityDoc {
                    display_name,
                    props,
                },
            )
        })
        .collect()
}

fn invoke_merge_driver(
    driver_template: &str,
    cwd: &Path,
    base: &Path,
    ours_out: &Path,
    theirs: &Path,
) -> Result<bool, Error> {
    let args = split_shell_tokens(driver_template);
    let Some(exe) = args.first() else {
        return Err(Error::Read("empty merge.unityyamlmerge.driver".into()));
    };
    let mut cmd = std::process::Command::new(exe);
    cmd.current_dir(cwd);
    for tok in &args[1..] {
        let substituted = tok
            .replace("%O", &base.to_string_lossy())
            .replace("%A", &ours_out.to_string_lossy())
            .replace("%B", &theirs.to_string_lossy());
        cmd.arg(substituted);
    }
    crate::cli::no_console_window(&mut cmd);
    let output = cmd.output().map_err(read_err)?;
    Ok(output.status.success())
}

fn split_shell_tokens(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    for ch in s.chars() {
        match quote {
            Some(q) if ch == q => quote = None,
            Some(_) => cur.push(ch),
            None if ch == '"' || ch == '\'' => quote = Some(ch),
            None if ch.is_whitespace() => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            None => cur.push(ch),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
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

fn read_smart_merge_driver(git: &GitCli, root: &Path) -> Result<Option<String>, Error> {
    let (code, stdout, _) = git.run_status(
        root,
        &["config", "--get", "merge.unityyamlmerge.driver"],
        None,
    )?;
    if code == 0 {
        let s = stdout.trim();
        Ok((!s.is_empty()).then_some(s.to_owned()))
    } else {
        Ok(None)
    }
}

fn has_unity_merge_attributes(repo: &Repo) -> bool {
    let info_ok = fs::read_to_string(repo.git_dir().join("info/attributes"))
        .map(|s| s.contains("merge=unityyamlmerge"))
        .unwrap_or(false);
    info_ok
        || fs::read_to_string(repo.root().join(".gitattributes"))
            .map(|s| s.contains("merge=unityyamlmerge"))
            .unwrap_or(false)
}

fn unity_version_key(ver: &str) -> Vec<u64> {
    ver.split(|c: char| !c.is_ascii_digit())
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse::<u64>().ok())
        .collect()
}

fn find_yaml_merge_tools(preferred: Option<&str>) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    if let Ok(env_path) = std::env::var("UNITY_YAML_MERGE") {
        let p = PathBuf::from(env_path.trim());
        if p.is_file() {
            found.push(p.to_string_lossy().into_owned());
        }
    }
    let mut hub_bases: Vec<PathBuf> = vec![
        PathBuf::from(r"C:\Program Files\Unity\Hub\Editor"),
        PathBuf::from(r"C:\Program Files (x86)\Unity\Hub\Editor"),
        PathBuf::from("/Applications/Unity/Hub/Editor"),
    ];
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        hub_bases.push(PathBuf::from(home).join("Unity/Hub/Editor"));
    }
    if let Some(appdata) = std::env::var_os("APPDATA") {
        let secondary = PathBuf::from(appdata).join("UnityHub/secondaryInstallPath.json");
        if let Ok(text) = fs::read_to_string(secondary)
            && let Ok(val) = serde_json::from_str::<serde_json::Value>(&text)
        {
            match val {
                serde_json::Value::String(s) if !s.trim().is_empty() => {
                    hub_bases.push(PathBuf::from(s));
                }
                serde_json::Value::Array(arr) => {
                    for item in arr {
                        if let Some(s) = item.as_str().filter(|s| !s.trim().is_empty()) {
                            hub_bases.push(PathBuf::from(s));
                        }
                    }
                }
                _ => {}
            }
        }
    }

    let mut versions: Vec<(String, PathBuf)> = Vec::new();
    for base in hub_bases {
        let Ok(entries) = fs::read_dir(&base) else {
            continue;
        };
        for e in entries.flatten() {
            let Ok(ver) = e.file_name().into_string() else {
                continue;
            };
            for rel in [
                r"Editor\Data\Tools\UnityYAMLMerge.exe",
                "Unity.app/Contents/Tools/UnityYAMLMerge",
                "Editor/Data/Tools/UnityYAMLMerge",
            ] {
                let exe = e.path().join(rel);
                if exe.is_file() {
                    versions.push((ver.clone(), exe));
                    break;
                }
            }
        }
    }
    let standalone = PathBuf::from("/opt/unity/Editor/Data/Tools/UnityYAMLMerge");
    if standalone.is_file() {
        versions.push((String::new(), standalone));
    }
    versions.sort_by(|a, b| {
        let a_pref = preferred == Some(a.0.as_str());
        let b_pref = preferred == Some(b.0.as_str());
        b_pref
            .cmp(&a_pref)
            .then_with(|| unity_version_key(&b.0).cmp(&unity_version_key(&a.0)))
            .then_with(|| b.0.cmp(&a.0))
    });
    for (_, exe) in versions {
        let s = exe.to_string_lossy().into_owned();
        if !found.contains(&s) {
            found.push(s);
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compare_unity_merge_separates_auto_merged_from_both_sides_verify() {
        let doc = |x: &str, name: &str, speed: &str| {
            format!(
                "--- !u!4 &100\nTransform:\n  m_Name: {name}\n  m_LocalPosition: {{x: {x}, y: 0, z: 0}}\n--- !u!114 &200\nMonoBehaviour:\n  m_Name: Engine\n  speed: {speed}\n"
            )
        };
        let base = doc("0", "Ship", "10");
        let ours = doc("1", "Ship", "20");
        let theirs = doc("0", "PlayerShip", "30");
        let merged = doc("1", "PlayerShip", "30");

        let file =
            compare_unity_merge("Assets/Prefabs/Ship.prefab", &base, &ours, &theirs, &merged);
        assert_eq!(file.auto_merged.len(), 2);
        assert!(
            file.auto_merged
                .iter()
                .any(|a| a.property == "m_LocalPosition" && a.side == "yours")
        );
        assert!(
            file.auto_merged
                .iter()
                .any(|a| a.property == "m_Name" && a.side == "theirs")
        );

        assert_eq!(file.verify.len(), 1);
        assert_eq!(file.verify[0].file_id, "200");
        assert_eq!(file.verify[0].property, "speed");
        assert_eq!(file.verify[0].ours.as_deref(), Some("20"));
        assert_eq!(file.verify[0].theirs.as_deref(), Some("30"));
        assert!(!file.verify[0].confirmed);
    }

    #[test]
    fn a_child_or_override_dropped_by_the_merge_is_flagged() {
        let doc = |children: &str, mods: &str| {
            format!(
                "--- !u!4 &100\nTransform:\n  m_Children:\n{children}--- !u!1001 &50\n\
                 PrefabInstance:\n  m_Modification:\n    m_Modifications:\n{mods}"
            )
        };
        let child = |id: u32| format!("  - {{fileID: {id}}}\n");
        let mod_of = |target: u32, value: u32| {
            format!(
                "    - target: {{fileID: {target}, guid: aa, type: 3}}\n      propertyPath: \
                 m_IsActive\n      value: {value}\n      objectReference: {{fileID: 0}}\n"
            )
        };
        let both_children = format!("{}{}", child(1), child(2));
        let base = doc(&both_children, &format!("{}{}", mod_of(7, 1), mod_of(8, 1)));
        let ours = doc(&both_children, &format!("{}{}", mod_of(7, 0), mod_of(8, 1)));
        let theirs = base.clone();
        // The merge loses the first child and ours' override of target 7.
        let merged = doc(&child(2), &format!("{}{}", mod_of(7, 1), mod_of(8, 1)));

        let file = compare_unity_merge("Assets/A.prefab", &base, &ours, &theirs, &merged);
        let flagged: Vec<&str> = file.verify.iter().map(|v| v.property.as_str()).collect();
        assert!(flagged.contains(&"m_Children[0]"), "{flagged:?}");
        assert!(
            flagged.contains(&"override:m_IsActive @7:aa"),
            "{flagged:?}"
        );
    }
}
