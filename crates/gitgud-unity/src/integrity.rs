use std::collections::{BTreeMap, HashSet};
use std::fs;

use serde::Serialize;

use crate::repo::Repo;
use crate::unity_scan::{is_unity_yaml_path, parse_doc_header};
use crate::unity_yaml::{GuidIndex, repo_guid_index};
use crate::yaml_text::parse_inline_ref;

const BUILTIN_GUIDS: [&str; 3] = [
    "00000000000000000000000000000000",
    "0000000000000000e000000000000000",
    "0000000000000000f000000000000000",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum IntegrityKind {
    DuplicateFileId,
    MissingFileId,
    MissingGuid,
}

/// Reference or duplicate-ID hazard found by post-merge integrity verification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct UnityIntegrityIssue {
    pub path: String,
    pub kind: IntegrityKind,
    pub file_id: Option<String>,
    pub detail: String,
}

/// Checks a resolved Unity YAML file for duplicate `&fileId` headers, missing internal refs, and unknown external GUIDs.
#[must_use]
pub fn check_file_integrity(
    path: &str,
    content: &str,
    guids: &GuidIndex,
) -> Vec<UnityIntegrityIssue> {
    if !content.contains("--- !u!") {
        return Vec::new();
    }
    let mut issues = Vec::new();
    let mut defined_counts: BTreeMap<String, usize> = BTreeMap::new();
    for raw in content.lines() {
        let line = raw.trim_end_matches('\r');
        if let Some((_, fid, _)) = parse_doc_header(line) {
            *defined_counts.entry(fid).or_default() += 1;
        }
    }
    for (fid, count) in &defined_counts {
        if *count > 1 {
            issues.push(UnityIntegrityIssue {
                path: path.to_owned(),
                kind: IntegrityKind::DuplicateFileId,
                file_id: Some(fid.clone()),
                detail: format!("Duplicate fileID &{fid} ({count} occurrences) in {path}"),
            });
        }
    }

    let mut reported_missing_fid = HashSet::new();
    let mut reported_missing_guid = HashSet::new();
    for raw in content.lines() {
        let line = raw.trim_end_matches('\r');
        if line.starts_with("--- !u!") || line.trim_start().starts_with('#') {
            continue;
        }
        for (fid, guid) in inline_refs(line) {
            if let Some(g) = guid {
                let gl = g.to_ascii_lowercase();
                if !guids.is_empty()
                    && !BUILTIN_GUIDS.contains(&gl.as_str())
                    && guids.resolve_guid(&gl).is_none()
                    && reported_missing_guid.insert(gl.clone())
                {
                    issues.push(UnityIntegrityIssue {
                        path: path.to_owned(),
                        kind: IntegrityKind::MissingGuid,
                        file_id: Some(fid),
                        detail: format!("Missing external asset GUID {gl} referenced in {path}"),
                    });
                }
            } else if fid != "0"
                && !defined_counts.contains_key(&fid)
                && reported_missing_fid.insert(fid.clone())
            {
                issues.push(UnityIntegrityIssue {
                    path: path.to_owned(),
                    kind: IntegrityKind::MissingFileId,
                    detail: format!("Missing internal reference {{fileID: {fid}}} in {path}"),
                    file_id: Some(fid),
                });
            }
        }
    }

    issues
}

/// The `{fileID: …, guid: …}` references written on `line`, outside quoted strings.
fn inline_refs(line: &str) -> Vec<(String, Option<String>)> {
    let mut refs = Vec::new();
    let mut brace_start: Option<usize> = None;
    let mut depth = 0usize;
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if in_double {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_double = false;
            }
            continue;
        }
        if in_single {
            if ch == '\'' {
                in_single = false;
            }
            continue;
        }
        match ch {
            '\'' => in_single = true,
            '"' => in_double = true,
            '{' => {
                if depth == 0 {
                    brace_start = Some(idx);
                }
                depth += 1;
            }
            '}' if depth > 0 => {
                depth -= 1;
                if depth == 0
                    && let Some(start) = brace_start.take()
                {
                    refs.extend(parse_inline_ref(&line[start..=idx]));
                }
            }
            _ => {}
        }
    }
    refs
}

/// Runs post-merge Unity YAML integrity verification over all resolved Unity files in `repo`.
#[must_use]
pub fn check_repo_unity_integrity(repo: &Repo, paths: &[String]) -> Vec<UnityIntegrityIssue> {
    let guids = repo_guid_index(repo);
    let mut out = Vec::new();
    for path in paths {
        if !is_unity_yaml_path(path) {
            continue;
        }
        let full = repo.root().join(path);
        let Ok(content) = fs::read_to_string(&full) else {
            continue;
        };
        out.extend(check_file_integrity(path, &content, &guids));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_ids_and_missing_references_are_reported() {
        let dir = tempfile::tempdir().unwrap();
        let assets = dir.path().join("Assets");
        fs::create_dir_all(&assets).unwrap();
        fs::write(assets.join("Mat.mat"), "mat").unwrap();
        fs::write(
            assets.join("Mat.mat.meta"),
            "fileFormatVersion: 2\nguid: 11111111111111111111111111111111\n",
        )
        .unwrap();
        let guids = GuidIndex::build(dir.path());

        let yaml = "\
--- !u!1 &100
GameObject:
  m_Name: DupA
--- !u!1 &100
GameObject:
  m_Name: Duplicate
  m_Component:
  - component: {fileID: 999}
--- !u!114 &200
MonoBehaviour:
  m_Script: {fileID: 11500000, guid: 99999999999999999999999999999999, type: 3}
";
        let issues = check_file_integrity("Assets/Arena.unity", yaml, &guids);
        for kind in [
            IntegrityKind::DuplicateFileId,
            IntegrityKind::MissingFileId,
            IntegrityKind::MissingGuid,
        ] {
            assert!(issues.iter().any(|i| i.kind == kind), "{kind:?}");
        }
    }

    #[test]
    fn check_file_integrity_ignores_braces_in_quotes_and_scans_packages() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("Assets")).unwrap();
        fs::create_dir_all(dir.path().join("Packages/MyPkg")).unwrap();
        let pkg_guid = "abcd0000000000000000000000000001";
        fs::write(
            dir.path().join("Packages/MyPkg/Shader.shader.meta"),
            format!("fileFormatVersion: 2\nguid: {pkg_guid}\n"),
        )
        .unwrap();
        let index = GuidIndex::build(dir.path());
        assert!(index.resolve_guid(pkg_guid).is_some());

        let yaml = format!(
            "--- !u!114 &1\nMonoBehaviour:\n  m_Note: \"{{fileID: 99999}}\"\n  m_Ref: {{fileID: 1, guid: {pkg_guid}, type: 3}}\n"
        );
        let issues = check_file_integrity("Assets/A.prefab", &yaml, &index);
        assert!(issues.is_empty(), "{issues:?}");
    }
}
