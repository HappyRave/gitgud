use std::collections::{BTreeMap, HashSet};
use std::fs;

use serde::Serialize;

use crate::repo::Repo;
use crate::unity_scan::{is_unity_yaml_path, parse_doc_header};
use crate::unity_yaml::{GuidIndex, repo_guid_index};
use crate::yaml_text::{parse_inline_ref, still_open};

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
    BrokenHierarchy,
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

/// Checks a resolved Unity YAML file for duplicate `&fileId` headers, missing internal refs,
/// unknown external GUIDs, and transforms with two parents or that are their own ancestor.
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
    let mut defined_counts: BTreeMap<&str, usize> = BTreeMap::new();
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
                file_id: Some((*fid).to_owned()),
                detail: format!("Duplicate fileID &{fid} ({count} occurrences) in {path}"),
            });
        }
    }

    let mut reported_missing_fid = HashSet::new();
    let mut reported_missing_guid = HashSet::new();
    // Unity wraps a long reference after a comma, and strings may span multiple lines.
    let mut wrapped = String::new();
    let mut open_quote: Option<char> = None;
    for raw in content.lines() {
        let line = raw.trim_end_matches('\r');
        if line.starts_with("--- !u!") {
            open_quote = None;
            wrapped.clear();
            continue;
        }
        if let Some(q) = open_quote {
            if !still_open(line, q, true) {
                open_quote = None;
            }
            continue;
        }
        if line.trim_start().starts_with('#') {
            wrapped.clear();
            continue;
        }
        if wrapped.is_empty()
            && let Some(q) = opened_multiline_quote(line)
        {
            open_quote = Some(q);
            continue;
        }
        wrapped.push_str(line);
        let (refs, open) = inline_refs(&wrapped);
        if open && line.ends_with(',') {
            continue;
        }
        wrapped.clear();
        for (fid, guid) in refs {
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
                && !defined_counts.contains_key(fid.as_str())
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

    for (file_id, problem) in hierarchy_problems(content) {
        issues.push(UnityIntegrityIssue {
            path: path.to_owned(),
            kind: IntegrityKind::BrokenHierarchy,
            detail: format!("Transform &{file_id} {problem} in {path}"),
            file_id: Some(file_id),
        });
    }
    issues
}

/// The transforms whose `m_Father` and place in an `m_Children` disagree, or loop.
fn hierarchy_problems(content: &str) -> Vec<(String, String)> {
    let mut father: BTreeMap<String, String> = BTreeMap::new();
    let mut listed: Vec<(String, String)> = Vec::new();
    let mut doc = String::new();
    let mut in_children = false;
    for line in content.lines() {
        let reference = |text: &str| parse_inline_ref(text).map(|(fid, _)| fid);
        if let Some((_, fid, _)) = parse_doc_header(line) {
            doc = fid.to_owned();
        } else if let Some(parent) = line.strip_prefix("  m_Father:").and_then(reference) {
            father.insert(doc.clone(), parent);
        } else if in_children && let Some(child) = line.strip_prefix("  - ").and_then(reference) {
            listed.push((doc.clone(), child));
            continue;
        }
        in_children = line.trim_end() == "  m_Children:";
    }

    let mut problems = Vec::new();
    for (parent, child) in listed {
        if let Some(named) = father.get(&child).filter(|named| **named != parent) {
            let problem = format!("is a child of &{parent}, but its parent is &{named}");
            problems.push((child, problem));
        }
    }
    let mut clear: HashSet<&String> = HashSet::new();
    for start in father.keys() {
        let mut chain = Vec::new();
        let mut next = Some(start);
        while let Some(id) = next.filter(|id| !clear.contains(id)) {
            if chain.contains(&id) {
                problems.push((id.clone(), "is its own ancestor".into()));
                break;
            }
            chain.push(id);
            next = father.get(id);
        }
        clear.extend(chain);
    }
    problems
}

/// The quote of the value `line` starts and doesn't end, if it's quoted: one further in
/// (`Player's Hat`) is only text.
fn opened_multiline_quote(line: &str) -> Option<char> {
    let mut item = line.trim_start();
    while let Some(rest) = item.strip_prefix("- ") {
        item = rest.trim_start();
    }
    let value = item.split_once(": ").map_or(item, |(_, v)| v.trim_start());
    let quote = value.chars().next().filter(|c| matches!(c, '\'' | '"'))?;
    still_open(&value[1..], quote, true).then_some(quote)
}

/// The `{fileID: …, guid: …}` references written on `line`, outside quoted strings, and
/// whether its last brace is still open.
fn inline_refs(line: &str) -> (Vec<(String, Option<String>)>, bool) {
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
    (refs, depth > 0)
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
    fn reads_a_reference_wrapped_over_two_lines() {
        let yaml = "--- !u!114 &1\nMonoBehaviour:\n  m_Ref: {fileID: 77,\n    type: 3}\n";
        let issues = check_file_integrity("a.asset", yaml, &GuidIndex::default());
        assert_eq!(issues.len(), 1, "{issues:?}");
        assert_eq!(issues[0].kind, IntegrityKind::MissingFileId);
    }

    #[test]
    fn a_quote_inside_a_plain_name_hides_nothing_after_it() {
        for name in ["Player's Hat", "5\" Gun", "- 'Tis: Bob's"] {
            let yaml = format!(
                "--- !u!114 &1\nMonoBehaviour:\n  m_Name: {name}\n  m_Ref: {{fileID: 77}}\n"
            );
            let issues = check_file_integrity("a.asset", &yaml, &GuidIndex::default());
            assert_eq!(issues.len(), 1, "{name}: {issues:?}");
        }
    }

    #[test]
    fn a_reference_written_in_a_quoted_text_over_several_lines_is_not_one() {
        let yaml = "--- !u!114 &1\nMonoBehaviour:\n  m_Text: 'it''s\n\n    {fileID: 77}'\n  \
                    m_List:\n  - \"one\n    {fileID: 78}\"\n  m_Ref: {fileID: 79}\n";
        let issues = check_file_integrity("a.asset", yaml, &GuidIndex::default());
        let ids: Vec<_> = issues.iter().filter_map(|i| i.file_id.as_deref()).collect();
        assert_eq!(ids, ["79"]);
    }

    #[test]
    fn two_parents_and_loops_are_reported() {
        let transform = |id: u32, father: u32, children: &[u32]| {
            let children: String = children
                .iter()
                .map(|c| format!("  - {{fileID: {c}}}\n"))
                .collect();
            format!(
                "--- !u!4 &{id}\nTransform:\n  m_Children:\n{children}  m_Father: {{fileID: {father}}}\n"
            )
        };
        let details = |yaml: String| -> Vec<String> {
            check_file_integrity("a.unity", &yaml, &GuidIndex::default())
                .into_iter()
                .map(|i| {
                    assert_eq!(i.kind, IntegrityKind::BrokenHierarchy);
                    i.detail
                })
                .collect()
        };
        let fine = transform(1, 0, &[2]) + &transform(2, 1, &[3]) + &transform(3, 2, &[]);
        assert!(details(fine).is_empty());
        let two_parents = transform(1, 0, &[3]) + &transform(2, 0, &[3]) + &transform(3, 2, &[]);
        assert_eq!(
            details(two_parents),
            ["Transform &3 is a child of &1, but its parent is &2 in a.unity"]
        );
        let looped = transform(1, 2, &[2]) + &transform(2, 1, &[1]);
        assert_eq!(
            details(looped),
            ["Transform &1 is its own ancestor in a.unity"]
        );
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
