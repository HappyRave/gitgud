use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::SystemTime;

use serde::Serialize;

use crate::diff::is_binary;
use crate::repo::{Error, Repo, read_err};
use crate::unity::{UNITY_YAML_EXTENSIONS, find_unity_root, read_meta_guid};
use crate::worktree::Side as WorktreeSide;

const BUILTIN_GUIDS: [&str; 3] = [
    "00000000000000000000000000000000",
    "0000000000000000e000000000000000",
    "0000000000000000f000000000000000",
];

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

/// Maps Unity `.meta` 32-hex GUIDs to asset paths relative to the Unity project root.
#[derive(Debug, Clone, Default)]
pub struct GuidIndex {
    guid_to_path: HashMap<String, String>,
    /// Every `.meta` file read, by path: its size, modified time and GUID.
    metas: HashMap<String, MetaStamp>,
    /// How many `.meta` files the last update had to read.
    reread: usize,
}

const INDEX_HEADER: &str = "gitgud guid index 1";

#[derive(Debug, Clone)]
struct MetaStamp {
    len: u64,
    modified: Option<SystemTime>,
    guid: Option<String>,
}

impl GuidIndex {
    /// Builds an in-memory GUID -> asset-path index by scanning `project_root/Assets`.
    #[must_use]
    pub fn build(project_root: &Path) -> Self {
        Self::update(project_root, None)
    }

    /// Rescans `project_root/Assets`, re-reading only the `.meta` files whose size or
    /// modified time differ from `previous`.
    #[must_use]
    pub(crate) fn update(project_root: &Path, previous: Option<&GuidIndex>) -> Self {
        let mut metas = HashMap::new();
        let mut reread = 0;
        for folder in ["Assets", "Packages"] {
            let dir = project_root.join(folder);
            if dir.is_dir() {
                let mut ancestors = Vec::new();
                if let Ok(c) = fs::canonicalize(&dir) {
                    ancestors.push(c);
                }
                walk_metas(
                    project_root,
                    &dir,
                    previous.map(|p| &p.metas),
                    &ancestors,
                    &mut metas,
                    &mut reread,
                );
            }
        }
        let mut raw: HashMap<&str, Vec<&str>> = HashMap::new();
        for (path, stamp) in &metas {
            if let Some(g) = &stamp.guid {
                raw.entry(g).or_default().push(path);
            }
        }
        let mut guid_to_path = HashMap::with_capacity(raw.len());
        for (guid, mut paths) in raw {
            paths.sort_unstable();
            let first = paths[0];
            let asset = first.strip_suffix(".meta").unwrap_or(first).to_owned();
            guid_to_path.insert(guid.to_owned(), asset);
        }
        Self {
            guid_to_path,
            metas,
            reread,
        }
    }

    /// Every `.meta` file (project-relative) by the GUID it holds; more than one is a collision.
    #[must_use]
    pub(crate) fn metas_by_guid(&self) -> HashMap<&str, Vec<&str>> {
        let mut out: HashMap<&str, Vec<&str>> = HashMap::new();
        for (path, stamp) in &self.metas {
            if let Some(g) = &stamp.guid {
                out.entry(g).or_default().push(path);
            }
        }
        out
    }

    /// How many `.meta` files the index knows.
    #[must_use]
    pub fn meta_count(&self) -> usize {
        self.metas.len()
    }

    /// Writes each `.meta` file's size, time and GUID to `file`, so the next session
    /// only re-reads the files that changed.
    pub(crate) fn save(&self, file: &Path) -> std::io::Result<()> {
        use std::fmt::Write;
        let mut out = String::with_capacity(self.metas.len() * 100);
        out.push_str(INDEX_HEADER);
        out.push('\n');
        for (path, s) in &self.metas {
            let time = s
                .modified
                .and_then(|m| m.duration_since(SystemTime::UNIX_EPOCH).ok())
                .map_or_else(|| "-".to_owned(), |d| d.as_nanos().to_string());
            let guid = s.guid.as_deref().unwrap_or("-");
            let _ = writeln!(out, "{}\t{time}\t{guid}\t{path}", s.len);
        }
        crate::atomic_file::write_atomic(file, out.as_bytes(), false)
    }

    /// The stamps [`Self::save`] wrote, to update from; `None` when there's no usable file.
    pub(crate) fn load(file: &Path) -> Option<Self> {
        let text = fs::read_to_string(file).ok()?;
        let mut lines = text.lines();
        if lines.next()? != INDEX_HEADER {
            return None;
        }
        let mut metas = HashMap::new();
        for line in lines {
            let mut f = line.splitn(4, '\t');
            let (Some(len), Some(time), Some(guid), Some(path)) =
                (f.next(), f.next(), f.next(), f.next())
            else {
                continue;
            };
            let Ok(len) = len.parse() else {
                continue;
            };
            let modified = time
                .parse::<u64>()
                .ok()
                .map(|n| SystemTime::UNIX_EPOCH + std::time::Duration::from_nanos(n));
            let guid = (guid != "-").then(|| guid.to_owned());
            metas.insert(
                path.to_owned(),
                MetaStamp {
                    len,
                    modified,
                    guid,
                },
            );
        }
        Some(Self {
            guid_to_path: HashMap::new(),
            metas,
            reread: 0,
        })
    }

    /// Resolves a 32-hex Unity asset GUID (case-insensitive) to its project-relative asset path.
    #[must_use]
    pub fn resolve_guid(&self, guid: &str) -> Option<&str> {
        self.guid_to_path
            .get(&guid.to_ascii_lowercase())
            .map(String::as_str)
    }

    /// Resolves a 32-hex GUID to its asset file stem or script name (e.g. `PlayerController.cs`).
    #[must_use]
    pub fn script_name(&self, guid: &str) -> Option<String> {
        let asset = self.resolve_guid(guid)?;
        let p = Path::new(asset);
        if p.extension().and_then(|e| e.to_str()) == Some("cs") {
            return p.file_name().and_then(|n| n.to_str()).map(str::to_owned);
        }
        p.file_stem().and_then(|n| n.to_str()).map(str::to_owned)
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.guid_to_path.is_empty()
    }
}

/// Collects the `.meta` files under `dir`; listing a folder gives each file's size and
/// time without opening it, so only new or changed files are read. Folders are
/// walked in parallel.
fn walk_metas(
    root: &Path,
    dir: &Path,
    previous: Option<&HashMap<String, MetaStamp>>,
    ancestors: &[PathBuf],
    out: &mut HashMap<String, MetaStamp>,
    reread: &mut usize,
) {
    use rayon::prelude::*;
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut dirs = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') || name.ends_with('~') {
            continue;
        }
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() || (kind.is_symlink() && path.is_dir()) {
            if let Ok(canon) = fs::canonicalize(&path)
                && !ancestors.contains(&canon)
            {
                let mut next = ancestors.to_vec();
                next.push(canon);
                dirs.push((path, next));
            }
            continue;
        }
        if !name.ends_with(".meta") {
            continue;
        }
        let Ok(rel) = path.strip_prefix(root) else {
            continue;
        };
        let rel = rel.to_string_lossy().replace('\\', "/");
        let (len, modified) = entry
            .metadata()
            .map_or((0, None), |m| (m.len(), m.modified().ok()));
        let guid = match previous.and_then(|p| p.get(&rel)) {
            Some(s) if s.len == len && s.modified == modified && modified.is_some() => {
                s.guid.clone()
            }
            _ => {
                *reread += 1;
                read_meta_guid(&path)
            }
        };
        out.insert(
            rel,
            MetaStamp {
                len,
                modified,
                guid,
            },
        );
    }
    let found: Vec<_> = dirs
        .par_iter()
        .map(|(d, next)| {
            let mut out = HashMap::new();
            let mut reread = 0;
            walk_metas(root, d, previous, next, &mut out, &mut reread);
            (out, reread)
        })
        .collect();
    for (metas, n) in found {
        out.extend(metas);
        *reread += n;
    }
}

/// Single property entry inside a Unity YAML object document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnityProp {
    pub value: String,
    pub line_idx: usize,
    pub indent: usize,
    pub key: String,
    pub is_mod_override: bool,
}

/// One YAML object document (`--- !u!<class_id> &<file_id>`).
#[derive(Debug, Clone)]
pub struct UnityDoc {
    pub file_id: String,
    pub class_id: u32,
    pub stripped: bool,
    pub start_line: usize,
    pub end_line: usize,
    pub root_type: String,
    pub props: BTreeMap<String, UnityProp>,
    pub name_hint: Option<String>,
    pub game_object_ref: Option<String>,
    pub father_ref: Option<String>,
    pub transform_parent_ref: Option<String>,
    pub script_guid: Option<String>,
}

/// Parsed multi-document Unity YAML asset or scene.
#[derive(Debug, Clone)]
pub struct UnityScene {
    pub docs: BTreeMap<String, UnityDoc>,
    pub ordered_ids: Vec<String>,
    pub game_object_names: HashMap<String, String>,
    pub transforms: HashMap<String, (Option<String>, Option<String>)>,
    pub go_to_transform: HashMap<String, String>,
}

impl UnityScene {
    /// Parses multi-document Unity YAML text.
    #[must_use]
    pub fn parse(text: &str) -> Self {
        let raw_lines: Vec<&str> = text.lines().map(|l| l.trim_end_matches('\r')).collect();

        let mut docs = BTreeMap::new();
        let mut ordered_ids = Vec::new();
        let mut game_object_names = HashMap::new();
        let mut transforms = HashMap::new();
        let mut go_to_transform = HashMap::new();

        let mut cur_idx = 0;
        while cur_idx < raw_lines.len() {
            let line = &raw_lines[cur_idx];
            if let Some((class_id, file_id, stripped)) = parse_doc_header(line) {
                let start_line = cur_idx;
                let mut end_line = start_line + 1;
                while end_line < raw_lines.len() && !raw_lines[end_line].starts_with("--- !u!") {
                    end_line += 1;
                }
                let doc = parse_single_doc(
                    &raw_lines[start_line..end_line],
                    start_line,
                    end_line,
                    class_id,
                    &file_id,
                    stripped,
                );
                if doc.class_id == 1
                    && let Some(name) = &doc.name_hint
                {
                    game_object_names.insert(doc.file_id.clone(), name.clone());
                } else if doc.class_id == 4 || doc.class_id == 224 {
                    if let Some(go) = &doc.game_object_ref {
                        go_to_transform.insert(go.clone(), doc.file_id.clone());
                    }
                    transforms.insert(
                        doc.file_id.clone(),
                        (doc.game_object_ref.clone(), doc.father_ref.clone()),
                    );
                }
                ordered_ids.push(file_id.clone());
                docs.insert(file_id, doc);
                cur_idx = end_line;
            } else {
                cur_idx += 1;
            }
        }

        Self {
            docs,
            ordered_ids,
            game_object_names,
            transforms,
            go_to_transform,
        }
    }

    /// Computes `(object_path, component_name)` for document `&file_id`.
    #[must_use]
    pub fn labels_for(&self, file_id: &str, guids: &GuidIndex) -> (String, String) {
        let Some(doc) = self.docs.get(file_id) else {
            return (format!("&{file_id}"), "Object".into());
        };
        let component = self.component_label(doc, guids);
        let obj_path = if doc.class_id == 1001 {
            self.prefab_instance_path(doc)
        } else if let Some(tid) = self.transform_for_doc(doc) {
            self.walk_transform_path(&tid)
                .or_else(|| doc.name_hint.clone())
                .unwrap_or_else(|| format!("{component} (&{file_id})"))
        } else if let Some(name) = &doc.name_hint {
            name.clone()
        } else {
            format!("{component} (&{file_id})")
        };
        (obj_path, component)
    }

    fn component_label(&self, doc: &UnityDoc, guids: &GuidIndex) -> String {
        if doc.class_id == 114 {
            if let Some(guid) = &doc.script_guid
                && let Some(script) = guids.script_name(guid)
            {
                return script;
            }
            return "MonoBehaviour".into();
        }
        if !doc.root_type.is_empty() {
            return doc.root_type.clone();
        }
        class_name(doc.class_id).to_owned()
    }

    fn prefab_instance_path(&self, doc: &UnityDoc) -> String {
        let overridden_name = doc.name_hint.as_deref();
        let parent_path = doc
            .transform_parent_ref
            .as_deref()
            .and_then(|tid| self.walk_transform_path(tid));
        match (parent_path, overridden_name) {
            (Some(p), Some(n)) => format!("{p} / {n}"),
            (Some(p), None) => format!("{p} / PrefabInstance"),
            (None, Some(n)) => n.to_owned(),
            (None, None) => format!("PrefabInstance (&{})", doc.file_id),
        }
    }

    fn transform_for_doc(&self, doc: &UnityDoc) -> Option<String> {
        if doc.class_id == 4 || doc.class_id == 224 {
            return Some(doc.file_id.clone());
        }
        if doc.class_id == 1 {
            return self.go_to_transform.get(&doc.file_id).cloned();
        }
        doc.game_object_ref
            .as_deref()
            .and_then(|go| self.go_to_transform.get(go))
            .cloned()
    }

    fn walk_transform_path(&self, start_transform: &str) -> Option<String> {
        let mut parts = Vec::new();
        let mut visited = HashSet::new();
        let mut cur = Some(start_transform.to_owned());
        for _ in 0..64 {
            let Some(tid) = cur else {
                break;
            };
            if !visited.insert(tid.clone()) {
                break;
            }
            let Some((go_ref, father_ref)) = self.transforms.get(&tid) else {
                break;
            };
            let name = go_ref
                .as_deref()
                .and_then(|go| self.game_object_names.get(go))
                .cloned()
                .unwrap_or_else(|| format!("&{tid}"));
            parts.push(name);
            cur = father_ref.clone();
        }
        if parts.is_empty() {
            None
        } else {
            parts.reverse();
            Some(parts.join(" / "))
        }
    }
}

/// Property-level difference on a single Unity object or component.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnityPropChange {
    pub property: String,
    pub before: Option<String>,
    pub after: Option<String>,
    pub before_display: Option<String>,
    pub after_display: Option<String>,
}

/// Object-level structural difference inside a Unity YAML file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnityObjectChange {
    pub file_id: String,
    pub object_path: String,
    pub component: String,
    pub kind: String,
    pub properties: Vec<UnityPropChange>,
}

/// Structural diff summary for a `.prefab`, `.unity`, or `.asset` file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnityYamlDiff {
    pub path: String,
    pub added_objects: usize,
    pub removed_objects: usize,
    pub modified_properties: usize,
    pub objects: Vec<UnityObjectChange>,
}

/// Reference or duplicate-ID hazard found by post-merge integrity verification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnityIntegrityIssue {
    pub path: String,
    pub kind: String,
    pub file_id: Option<String>,
    pub detail: String,
}

/// Unity repository hygiene summary (`.gitignore`, `.gitattributes`, `Force Text`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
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

/// Formats a raw YAML property value into a human-friendly display string when it holds asset GUIDs or internal fileIDs.
#[must_use]
pub fn format_value_display(raw: &str, scene: &UnityScene, guids: &GuidIndex) -> String {
    let trimmed = raw.trim();
    if let Some((fid, guid)) = parse_inline_ref(trimmed) {
        if let Some(g) = guid {
            if let Some(asset) = guids.resolve_guid(&g) {
                return asset.to_owned();
            }
            return trimmed.to_owned();
        }
        if fid == "0" {
            return "None".to_owned();
        }
        if let Some(target_doc) = scene.docs.get(&fid) {
            let (obj_path, comp) = scene.labels_for(&fid, guids);
            if target_doc.class_id == 1 {
                return obj_path;
            }
            return format!("{obj_path} ({comp})");
        }
    }
    trimmed.to_owned()
}

/// Computes a structural diff between optional `before` and `after` Unity YAML texts.
#[must_use]
pub fn diff_unity_yaml(
    path: &str,
    before: Option<&str>,
    after: Option<&str>,
    guids: &GuidIndex,
) -> UnityYamlDiff {
    let b_scene = before
        .filter(|s| s.contains("--- !u!"))
        .map(UnityScene::parse);
    let a_scene = after
        .filter(|s| s.contains("--- !u!"))
        .map(UnityScene::parse);
    diff_scenes(path, b_scene.as_ref(), a_scene.as_ref(), guids)
}

/// As [`diff_unity_yaml`], over scenes already parsed.
pub(crate) fn diff_scenes(
    path: &str,
    b_scene: Option<&UnityScene>,
    a_scene: Option<&UnityScene>,
    guids: &GuidIndex,
) -> UnityYamlDiff {
    let mut ids: Vec<String> = Vec::new();
    let mut seen = HashSet::new();
    if let Some(s) = &a_scene {
        for id in &s.ordered_ids {
            if seen.insert(id.clone()) {
                ids.push(id.clone());
            }
        }
    }
    if let Some(s) = &b_scene {
        for id in &s.ordered_ids {
            if seen.insert(id.clone()) {
                ids.push(id.clone());
            }
        }
    }

    let empty_scene = UnityScene::parse("");
    let b_ref = b_scene.unwrap_or(&empty_scene);
    let a_ref = a_scene.unwrap_or(&empty_scene);

    let mut added_objects = 0usize;
    let mut removed_objects = 0usize;
    let mut modified_properties = 0usize;
    let mut objects = Vec::new();

    for file_id in ids {
        let bd = b_ref.docs.get(&file_id);
        let ad = a_ref.docs.get(&file_id);
        let (kind, scene_for_labels) = match (bd, ad) {
            (None, Some(_)) => {
                added_objects += 1;
                ("added", a_ref)
            }
            (Some(_), None) => {
                removed_objects += 1;
                ("removed", b_ref)
            }
            (Some(_), Some(_)) => ("modified", a_ref),
            (None, None) => continue,
        };
        let (object_path, component) = scene_for_labels.labels_for(&file_id, guids);

        let mut all_props = BTreeSet::new();
        if let Some(d) = bd {
            all_props.extend(d.props.keys().cloned());
        }
        if let Some(d) = ad {
            all_props.extend(d.props.keys().cloned());
        }

        let mut changes = Vec::new();
        for prop in all_props {
            let bv = bd.and_then(|d| d.props.get(&prop)).map(|p| p.value.clone());
            let av = ad.and_then(|d| d.props.get(&prop)).map(|p| p.value.clone());
            if bv == av {
                continue;
            }
            let before_display = bv.as_deref().map(|v| format_value_display(v, b_ref, guids));
            let after_display = av.as_deref().map(|v| format_value_display(v, a_ref, guids));
            changes.push(UnityPropChange {
                property: prop,
                before: bv,
                after: av,
                before_display,
                after_display,
            });
        }

        if kind == "modified" && changes.is_empty() {
            continue;
        }
        modified_properties += changes.len();
        objects.push(UnityObjectChange {
            file_id,
            object_path,
            component,
            kind: kind.to_owned(),
            properties: changes,
        });
    }

    UnityYamlDiff {
        path: path.to_owned(),
        added_objects,
        removed_objects,
        modified_properties,
        objects,
    }
}

// LFS pointers become the locally cached object; never downloads (a missing one is Refused).
fn resolve_lfs(repo: &Repo, path: &str, bytes: Option<Vec<u8>>) -> Result<Option<Vec<u8>>, Error> {
    bytes
        .map(|b| repo.lfs_resolve_with_fetch(None, path, b, 0))
        .transpose()
}

/// Builds the structural diff for a working-copy Unity YAML file (staged or unstaged).
///
/// # Errors
/// [`Error::Refused`] if the file is binary or lacks Unity YAML headers.
pub fn worktree_unity_diff(
    repo: &Repo,
    path: &str,
    side: WorktreeSide,
) -> Result<UnityYamlDiff, Error> {
    if !is_unity_yaml_path(path) {
        return Err(Error::Refused(format!("{path} is not a Unity YAML file")));
    }
    unity_diff_of(repo, path, repo.versions(path, side)?)
}

/// Builds the structural diff for a Unity YAML file inside a historical commit.
///
/// # Errors
/// [`Error::Read`] on git read failure or [`Error::Refused`] if binary/non-Unity YAML.
pub fn commit_unity_diff(repo: &Repo, id: &str, path: &str) -> Result<UnityYamlDiff, Error> {
    if !is_unity_yaml_path(path) {
        return Err(Error::Refused(format!("{path} is not a Unity YAML file")));
    }
    unity_diff_of(repo, path, repo.commit_file_versions(id, path)?)
}

/// The structural diff between two versions of Unity YAML `path` (LFS resolved locally).
///
/// # Errors
/// [`Error::Refused`] if binary / not Unity YAML, [`Error::Read`] on a read failure.
pub(crate) fn unity_diff_of(
    repo: &Repo,
    path: &str,
    v: crate::worktree::Versions,
) -> Result<UnityYamlDiff, Error> {
    if !is_unity_yaml_path(path) {
        return Err(Error::Refused(format!("{path} is not a Unity YAML file")));
    }
    let old = resolve_lfs(repo, path, v.old)?;
    let new = resolve_lfs(repo, path, v.new)?;
    let old_bytes = old.as_deref().unwrap_or(&[]);
    let new_bytes = new.as_deref().unwrap_or(&[]);
    if is_binary(old_bytes) || is_binary(new_bytes) {
        return Err(Error::Refused(format!("{path} is binary")));
    }
    let old_s = old.map(|b| String::from_utf8_lossy(&b).into_owned());
    let new_s = new.map(|b| String::from_utf8_lossy(&b).into_owned());
    if !old_s.as_deref().is_some_and(|s| s.contains("--- !u!"))
        && !new_s.as_deref().is_some_and(|s| s.contains("--- !u!"))
    {
        return Err(Error::Refused(format!(
            "{path} does not contain Unity YAML documents"
        )));
    }
    let guids = repo_guid_index(repo);
    Ok(diff_unity_yaml(
        path,
        old_s.as_deref(),
        new_s.as_deref(),
        &guids,
    ))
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
                kind: "duplicateFileId".into(),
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
                        let snippet = &line[start..=idx];
                        if let Some((fid, guid)) = parse_inline_ref(snippet) {
                            if let Some(g) = guid {
                                let gl = g.to_ascii_lowercase();
                                if !guids.is_empty()
                                    && !BUILTIN_GUIDS.contains(&gl.as_str())
                                    && guids.resolve_guid(&gl).is_none()
                                    && reported_missing_guid.insert(gl.clone())
                                {
                                    issues.push(UnityIntegrityIssue {
                                        path: path.to_owned(),
                                        kind: "missingGuid".into(),
                                        file_id: Some(fid),
                                        detail: format!(
                                            "Missing external asset GUID {gl} referenced in {path}"
                                        ),
                                    });
                                }
                            } else if fid != "0"
                                && !defined_counts.contains_key(&fid)
                                && reported_missing_fid.insert(fid.clone())
                            {
                                issues.push(UnityIntegrityIssue {
                                    path: path.to_owned(),
                                    kind: "missingFileId".into(),
                                    file_id: Some(fid.clone()),
                                    detail: format!(
                                        "Missing internal reference {{fileID: {fid}}} in {path}"
                                    ),
                                });
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    issues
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

    let gitignore_path = root.join(".gitignore");
    let has_gitignore = gitignore_path.is_file();
    let gitignore_body = fs::read_to_string(&gitignore_path)
        .unwrap_or_default()
        .to_ascii_lowercase();
    let gitignore_missing = GITIGNORE_REQUIRED
        .iter()
        .filter(|(needle, _)| !gitignore_has_folder(&gitignore_body, needle))
        .map(|(_, line)| (*line).to_owned())
        .collect();

    let gitattrs_path = root.join(".gitattributes");
    let has_gitattributes = gitattrs_path.is_file();
    let gitattrs_body = fs::read_to_string(&gitattrs_path)
        .unwrap_or_default()
        .to_ascii_lowercase();
    let gitattributes_missing = GITATTRIBUTES_REQUIRED
        .iter()
        .filter(|(prefix, _)| {
            !gitattrs_body
                .lines()
                .map(str::trim)
                .any(|l| !l.starts_with('#') && l.starts_with(prefix))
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
        append_missing_lines(&root.join(".gitignore"), &status.gitignore_missing)?;
    }
    if write_gitattributes && !status.gitattributes_missing.is_empty() {
        append_missing_lines(&root.join(".gitattributes"), &status.gitattributes_missing)?;
    }
    unity_repo_setup_status(repo)
}

fn append_missing_lines(path: &Path, additions: &[String]) -> Result<(), Error> {
    let mut existing = fs::read_to_string(path).unwrap_or_default();
    if !existing.is_empty() && !existing.ends_with('\n') {
        existing.push('\n');
    }
    for line in additions {
        existing.push_str(line);
        existing.push('\n');
    }
    fs::write(path, existing).map_err(read_err)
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

/// Where the GUID index of `repo`'s work tree is saved between sessions.
pub(crate) fn guid_index_file(repo: &Repo) -> std::path::PathBuf {
    repo.git_dir().join("gitgud").join("guid-index")
}

/// The repo's GUID index: built once (from the saved one when there is one) and
/// brought up to date after [`forget_guid_index`], saved whenever it changed.
pub(crate) fn repo_guid_index(repo: &Repo) -> Arc<GuidIndex> {
    let mut cached = repo.guid_index.lock().expect("guid index lock poisoned");
    let stale = repo.guid_index_stale.swap(false, Ordering::AcqRel);
    if let Some(index) = cached.as_ref()
        && !stale
    {
        return index.clone();
    }
    let Some(project) = find_unity_root(repo.root()) else {
        let empty = Arc::new(GuidIndex::default());
        *cached = Some(empty.clone());
        return empty;
    };
    let file = guid_index_file(repo);
    let previous = cached
        .clone()
        .or_else(|| GuidIndex::load(&file).map(Arc::new));
    let index = Arc::new(GuidIndex::update(&project, previous.as_deref()));
    let changed = index.reread > 0 || previous.is_none_or(|p| p.metas.len() != index.metas.len());
    if changed && let Err(e) = index.save(&file) {
        eprintln!(
            "gitgud: cannot save the GUID index to {}: {e}",
            file.display()
        );
    }
    *cached = Some(index.clone());
    index
}

/// Drops the GUID index from memory and disk; the next use rebuilds it from scratch.
pub(crate) fn clear_guid_index(repo: &Repo) -> Result<(), Error> {
    *repo.guid_index.lock().expect("guid index lock poisoned") = None;
    match fs::remove_file(guid_index_file(repo)) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(read_err(e)),
    }
}

/// Marks the GUID index out of date, so its next use re-reads the `.meta` files that
/// changed, and drops the model infos read from the index or work tree.
pub(crate) fn forget_guid_index(repo: &Repo) {
    repo.guid_index_stale.store(true, Ordering::Release);
    repo.model_infos
        .lock()
        .expect("model info lock poisoned")
        .forget_live();
    repo.ignored.lock().expect("ignored lock poisoned").clear();
    repo.inline_sources
        .lock()
        .expect("inline source lock poisoned")
        .clear();
    repo.listings
        .lock()
        .expect("listings lock poisoned")
        .retain(|(origin, _)| matches!(origin, crate::model::cache::Origin::Tree(_)));
}

pub(crate) fn parse_doc_header(line: &str) -> Option<(u32, String, bool)> {
    let rest = line.strip_prefix("--- !u!")?;
    let (cls_s, after_cls) = rest.split_once('&')?;
    let class_id = cls_s.trim().parse::<u32>().ok()?;
    let mut parts = after_cls.split_whitespace();
    let file_id = parts.next()?.to_owned();
    let stripped = parts.any(|p| p == "stripped");
    Some((class_id, file_id, stripped))
}

fn parse_single_doc(
    lines: &[&str],
    start_line: usize,
    end_line: usize,
    class_id: u32,
    file_id: &str,
    stripped: bool,
) -> UnityDoc {
    let mut root_type = String::new();
    let mut props: BTreeMap<String, UnityProp> = BTreeMap::new();
    let mut name_hint: Option<String> = None;
    let mut game_object_ref: Option<String> = None;
    let mut father_ref: Option<String> = None;
    let mut transform_parent_ref: Option<String> = None;
    let mut script_guid: Option<String> = None;

    // Open path segments with the indent of their lines: `key`, or `[n]` for a
    // list item, whose lines sit one deeper than its `- `.
    let mut stack: Vec<(usize, String)> = Vec::new();
    let mut seq_counters: HashMap<String, usize> = HashMap::new();
    // The PrefabInstance `m_Modifications` entry being read, with its `- ` indent.
    let mut modification: Option<(usize, Modification)> = None;

    let mut next = 1;
    while next < lines.len() {
        let line_idx = start_line + next;
        let line = lines[next];
        next += 1;
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        if indent == 0 && trimmed.ends_with(':') && !trimmed.contains(' ') {
            if let Some((_, m)) = modification.take() {
                m.flush(&mut props, &mut name_hint);
            }
            root_type = trimmed.trim_end_matches(':').to_owned();
            stack.clear();
            continue;
        }
        let is_seq_item = trimmed.starts_with("- ");
        let body = if is_seq_item {
            trimmed[2..].trim()
        } else {
            trimmed
        };

        if let Some((mod_indent, mut m)) = modification.take() {
            if indent > mod_indent || (indent == mod_indent && is_seq_item) {
                if indent == mod_indent {
                    m.flush(&mut props, &mut name_hint);
                    m = Modification::default();
                }
                if let Some((k, v)) = body.split_once(':') {
                    let at = if is_seq_item { indent + 2 } else { indent };
                    let value = continued(lines, &mut next, at, v.trim());
                    m.feed(k.trim(), value, line_idx);
                }
                modification = Some((mod_indent, m));
                continue;
            }
            m.flush(&mut props, &mut name_hint);
        }

        while stack.last().is_some_and(|(ind, _)| {
            if is_seq_item {
                *ind > indent
            } else {
                *ind >= indent
            }
        }) {
            stack.pop();
        }

        if class_id == 1001 && is_seq_item && stack.iter().any(|(_, seg)| seg == "m_Modifications")
        {
            let mut m = Modification::default();
            if let Some((k, v)) = body.split_once(':') {
                let value = continued(lines, &mut next, indent + 2, v.trim());
                m.feed(k.trim(), value, line_idx);
            }
            modification = Some((indent, m));
            continue;
        }

        if is_seq_item {
            let prefix = join_path(&stack);
            let counter = seq_counters.entry(prefix.clone()).or_insert(0);
            let n = *counter;
            *counter += 1;
            if body.starts_with('{') || body.starts_with('[') || !body.contains(':') {
                let value = continued(lines, &mut next, indent, body);
                props.insert(
                    format!("{prefix}[{n}]"),
                    UnityProp {
                        value,
                        line_idx,
                        indent,
                        key: format!("[{n}]"),
                        is_mod_override: false,
                    },
                );
                continue;
            }
            stack.push((indent + 1, format!("[{n}]")));
        }
        // A list item's keys sit after its `- `.
        let indent = if is_seq_item { indent + 2 } else { indent };

        if let Some((k, v)) = body.split_once(':') {
            let key = k.trim();
            let val = v.trim();
            let parent_prefix = join_path(&stack);
            if val.is_empty() {
                stack.push((indent, key.to_owned()));
            } else {
                let val = continued(lines, &mut next, indent, val);
                let val = val.as_str();
                let full_key = if parent_prefix.is_empty() {
                    key.to_owned()
                } else {
                    format!("{parent_prefix}.{key}")
                };

                if key == "m_Name" && name_hint.is_none() {
                    name_hint = Some(val.to_owned());
                } else if full_key == "m_GameObject"
                    && let Some((fid, None)) = parse_inline_ref(val)
                    && fid != "0"
                {
                    game_object_ref = Some(fid);
                } else if full_key == "m_Father"
                    && let Some((fid, None)) = parse_inline_ref(val)
                    && fid != "0"
                {
                    father_ref = Some(fid);
                } else if full_key == "m_Modification.m_TransformParent"
                    && let Some((fid, None)) = parse_inline_ref(val)
                    && fid != "0"
                {
                    transform_parent_ref = Some(fid);
                } else if full_key == "m_Script"
                    && let Some((_, Some(g))) = parse_inline_ref(val)
                {
                    script_guid = Some(g);
                }

                props.insert(
                    full_key,
                    UnityProp {
                        value: val.to_owned(),
                        line_idx,
                        indent,
                        key: key.to_owned(),
                        is_mod_override: false,
                    },
                );
            }
        }
    }
    if let Some((_, m)) = modification {
        m.flush(&mut props, &mut name_hint);
    }

    UnityDoc {
        file_id: file_id.to_owned(),
        class_id,
        stripped,
        start_line,
        end_line,
        root_type,
        props,
        name_hint,
        game_object_ref,
        father_ref,
        transform_parent_ref,
        script_guid,
    }
}

/// One `m_Modifications` entry of a PrefabInstance, filled as its lines come.
#[derive(Default)]
struct Modification {
    target: Option<String>,
    guid: Option<String>,
    path: Option<String>,
    value: Option<(String, usize)>,
    object: Option<(String, usize)>,
}

impl Modification {
    fn feed(&mut self, key: &str, value: String, line_idx: usize) {
        match key {
            "target" => {
                if let Some((fid, guid)) = parse_inline_ref(&value) {
                    self.target = Some(fid);
                    self.guid = guid;
                }
            }
            "propertyPath" => self.path = Some(value),
            "value" => self.value = Some((value, line_idx)),
            "objectReference" => self.object = Some((value, line_idx)),
            _ => {}
        }
    }

    /// Adds the entry as `override:<propertyPath> @<target fileID>`: one prefab
    /// instance overrides the same property on many of its objects. The first
    /// `m_Name` override names the instance.
    fn flush(self, props: &mut BTreeMap<String, UnityProp>, name_hint: &mut Option<String>) {
        let Some(path) = self.path else {
            return;
        };
        let (value, line_idx, key) = match (self.value, self.object) {
            (Some((v, vline)), Some((o, oline))) if !is_zero_ref(&o) => {
                if v.is_empty() {
                    (o, oline, "objectReference")
                } else {
                    (format!("{v} / {o}"), vline, "value")
                }
            }
            (Some((v, line)), _) => (v, line, "value"),
            (None, Some((o, line))) => (o, line, "objectReference"),
            (None, None) => return,
        };
        if path == "m_Name" && name_hint.is_none() && !value.is_empty() {
            *name_hint = Some(value.clone());
        }
        let target = self.target.as_deref().unwrap_or("?");
        let prop_key = match &self.guid {
            Some(g) => format!("override:{path} @{target}:{g}"),
            None => format!("override:{path} @{target}"),
        };
        props.insert(
            prop_key,
            UnityProp {
                value,
                line_idx,
                indent: 6,
                key: key.to_owned(),
                is_mod_override: true,
            },
        );
    }
}

/// `stack`'s segments as a property path: `a.b[2].c`.
fn join_path(stack: &[(usize, String)]) -> String {
    let mut out = String::new();
    for (_, seg) in stack {
        if !out.is_empty() && !seg.starts_with('[') {
            out.push('.');
        }
        out.push_str(seg);
    }
    out
}

/// `head`, the value on a key's line, with the rest of it when it wraps: lines
/// deeper than `indent`, or up to the closing quote when `head` opens one (Unity
/// wraps long strings and flow mappings). Folded as YAML does: a line break is a
/// space, a blank line a newline.
fn continued(lines: &[&str], next: &mut usize, indent: usize, head: &str) -> String {
    if head.is_empty() {
        return String::new();
    }
    let quote = head.chars().next().filter(|c| *c == '\'' || *c == '"');
    let mut open = quote.is_some_and(|q| crate::unity_merge::tree::still_open(&head[1..], q, true));
    let mut value = head.to_owned();
    while *next < lines.len() {
        let line = lines[*next];
        let text = line.trim();
        if !open {
            let deeper = |l: &&str| l.len() - l.trim_start().len() > indent;
            let goes_on = if text.is_empty() {
                lines[*next..]
                    .iter()
                    .find(|l| !l.trim().is_empty())
                    .is_some_and(deeper)
            } else {
                deeper(&line)
            };
            if !goes_on {
                break;
            }
        }
        *next += 1;
        if text.is_empty() {
            value.push('\n');
        } else {
            if !value.ends_with('\n') {
                value.push(' ');
            }
            value.push_str(text);
        }
        if let Some(q) = quote
            && open
        {
            open = crate::unity_merge::tree::still_open(text, q, true);
        }
    }
    value
}

fn is_zero_ref(s: &str) -> bool {
    let trimmed = s.trim();
    trimmed == "{fileID: 0}" || trimmed == "{fileID:0}"
}

fn parse_inline_ref(raw: &str) -> Option<(String, Option<String>)> {
    let trimmed = raw.trim();
    if !trimmed.starts_with('{') || !trimmed.ends_with('}') {
        return None;
    }
    let inner = &trimmed[1..trimmed.len() - 1];
    let mut fid: Option<String> = None;
    let mut guid: Option<String> = None;
    for part in inner.split(',') {
        let Some((k, v)) = part.split_once(':') else {
            continue;
        };
        match k.trim() {
            "fileID" => fid = Some(v.trim().to_owned()),
            "guid" => guid = Some(v.trim().to_ascii_lowercase()),
            _ => {}
        }
    }
    fid.map(|id| (id, guid))
}

fn class_name(id: u32) -> &'static str {
    match id {
        1 => "GameObject",
        4 => "Transform",
        20 => "Camera",
        21 => "Material",
        23 => "MeshRenderer",
        33 => "MeshFilter",
        54 => "Rigidbody",
        64 => "MeshCollider",
        65 => "BoxCollider",
        82 => "AudioSource",
        95 => "Animator",
        108 => "Light",
        114 => "MonoBehaviour",
        135 => "SphereCollider",
        136 => "CapsuleCollider",
        212 => "SpriteRenderer",
        222 => "CanvasRenderer",
        223 => "Canvas",
        224 => "RectTransform",
        225 => "CanvasGroup",
        1001 => "PrefabInstance",
        _ => "Object",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guid_index_catches_up_with_added_changed_and_deleted_metas() {
        let repo = crate::testing::TestRepo::init();
        let meta = |guid: &str| format!("fileFormatVersion: 2\nguid: {guid}\n");
        let (a, b, c, d) = (
            "aaaa0000000000000000000000000001",
            "bbbb0000000000000000000000000002",
            "cccc0000000000000000000000000003",
            "dddd0000000000000000000000000004",
        );
        repo.write(
            "ProjectSettings/ProjectVersion.txt",
            "m_EditorVersion: 6000.0.1f1\n",
        )
        .write("Assets/a.png.meta", &meta(a))
        .write("Assets/Old/d.png.meta", &meta(d));
        let r = crate::repo::open(repo.path()).unwrap();
        let first = repo_guid_index(&r);
        assert_eq!(first.resolve_guid(a), Some("Assets/a.png"));
        assert!(Arc::ptr_eq(&first, &repo_guid_index(&r)));

        repo.write(
            "Assets/a.png.meta",
            &format!("{}TextureImporter:\n", meta(c)),
        )
        .write("Assets/New/b.png.meta", &meta(b));
        std::fs::remove_dir_all(repo.path().join("Assets/Old")).unwrap();
        forget_guid_index(&r);
        let now = repo_guid_index(&r);
        assert_eq!(now.resolve_guid(a), None);
        assert_eq!(now.resolve_guid(c), Some("Assets/a.png"));
        assert_eq!(now.resolve_guid(b), Some("Assets/New/b.png"));
        assert_eq!(now.resolve_guid(d), None);
    }

    #[test]
    fn saves_the_guid_index_for_the_next_session() {
        let repo = crate::testing::TestRepo::init();
        let a = "aaaa0000000000000000000000000001";
        repo.write(
            "ProjectSettings/ProjectVersion.txt",
            "m_EditorVersion: 6000.0.1f1\n",
        )
        .write(
            "Assets/a b.png.meta",
            &format!("fileFormatVersion: 2\nguid: {a}\n"),
        )
        .write("Assets/plain.txt", "x");
        let first = crate::repo::open(repo.path()).unwrap();
        assert_eq!(repo_guid_index(&first).reread, 1);
        let file = guid_index_file(&first);
        assert!(file.is_file());

        let next = crate::repo::open(repo.path()).unwrap();
        let index = repo_guid_index(&next);
        assert_eq!(index.reread, 0, "every stamp matched the saved one");
        assert_eq!(index.resolve_guid(a), Some("Assets/a b.png"));
        assert_eq!(index.meta_count(), 1);

        clear_guid_index(&next).unwrap();
        assert!(!file.exists());
        assert_eq!(repo_guid_index(&next).reread, 1);
    }

    fn sample_scene(player_speed: &str, guid: &str) -> String {
        format!(
            "%YAML 1.1\n\
--- !u!1 &10\n\
GameObject:\n\
  m_Name: Root\n\
--- !u!4 &11\n\
Transform:\n\
  m_GameObject: {{fileID: 10}}\n\
  m_Father: {{fileID: 0}}\n\
--- !u!1 &20\n\
GameObject:\n\
  m_Name: Player\n\
--- !u!4 &21\n\
Transform:\n\
  m_GameObject: {{fileID: 20}}\n\
  m_Father: {{fileID: 11}}\n\
  m_LocalPosition: {{x: 0, y: 1, z: 0}}\n\
--- !u!114 &22\n\
MonoBehaviour:\n\
  m_GameObject: {{fileID: 20}}\n\
  m_Script: {{fileID: 11500000, guid: {guid}, type: 3}}\n\
  moveSpeed: {player_speed}\n"
        )
    }

    #[test]
    fn resolves_hierarchy_and_script_names_in_structural_diff() {
        let dir = tempfile::tempdir().unwrap();
        let assets = dir.path().join("Assets/Scripts");
        fs::create_dir_all(&assets).unwrap();
        let script_guid = "abcdef0123456789abcdef0123456789";
        fs::write(assets.join("PlayerMover.cs"), "class PlayerMover {}").unwrap();
        fs::write(
            assets.join("PlayerMover.cs.meta"),
            format!("fileFormatVersion: 2\nguid: {script_guid}\n"),
        )
        .unwrap();

        let guids = GuidIndex::build(dir.path());
        let before = sample_scene("5", script_guid);
        let after = sample_scene("12", script_guid);

        let diff = diff_unity_yaml(
            "Assets/Scenes/Main.unity",
            Some(&before),
            Some(&after),
            &guids,
        );
        assert_eq!(diff.added_objects, 0);
        assert_eq!(diff.removed_objects, 0);
        assert_eq!(diff.modified_properties, 1);
        assert_eq!(diff.objects.len(), 1);
        assert_eq!(diff.objects[0].object_path, "Root / Player");
        assert_eq!(diff.objects[0].component, "PlayerMover.cs");
        assert_eq!(diff.objects[0].properties[0].property, "moveSpeed");
        assert_eq!(diff.objects[0].properties[0].before.as_deref(), Some("5"));
        assert_eq!(diff.objects[0].properties[0].after.as_deref(), Some("12"));
    }

    #[test]
    fn parses_prefab_instance_modifications_and_checks_integrity() {
        let dir = tempfile::tempdir().unwrap();
        let assets = dir.path().join("Assets");
        fs::create_dir_all(&assets).unwrap();
        let valid_guid = "11111111111111111111111111111111";
        fs::write(assets.join("Mat.mat"), "mat").unwrap();
        fs::write(
            assets.join("Mat.mat.meta"),
            format!("fileFormatVersion: 2\nguid: {valid_guid}\n"),
        )
        .unwrap();
        let guids = GuidIndex::build(dir.path());

        let yaml = format!(
            "\
--- !u!1001 &50
PrefabInstance:
  m_Modification:
    m_TransformParent: {{fileID: 0}}
    m_Modifications:
    - target: {{fileID: 1, guid: {valid_guid}, type: 3}}
      propertyPath: m_Name
      value: Boss
      objectReference: {{fileID: 0}}
--- !u!1 &100
GameObject:
  m_Name: DupA
--- !u!1 &100
GameObject:
  m_Name: Duplicate
  m_Component:
  - component: {{fileID: 999}}
--- !u!114 &200
MonoBehaviour:
  m_Script: {{fileID: 11500000, guid: 99999999999999999999999999999999, type: 3}}
"
        );
        let scene = UnityScene::parse(&yaml);
        assert_eq!(
            scene.docs["50"].props[&format!("override:m_Name @1:{valid_guid}")].value,
            "Boss"
        );

        let issues = check_file_integrity("Assets/Arena.unity", &yaml, &guids);
        assert!(issues.iter().any(|i| i.kind == "duplicateFileId"));
        assert!(issues.iter().any(|i| i.kind == "missingFileId"));
        assert!(issues.iter().any(|i| i.kind == "missingGuid"));
    }

    fn changed_props(before: &str, after: &str) -> Vec<(String, Option<String>, Option<String>)> {
        let guids = GuidIndex::build(tempfile::tempdir().unwrap().path());
        diff_unity_yaml("a.asset", Some(before), Some(after), &guids)
            .objects
            .into_iter()
            .flat_map(|o| o.properties)
            .map(|p| (p.property, p.before, p.after))
            .collect()
    }

    #[test]
    fn every_record_of_a_list_keeps_its_own_fields() {
        let doc = |first: &str, second: &str| {
            format!(
                "--- !u!114 &1\nMonoBehaviour:\n  waves:\n  - name: a\n    count: {first}\n    \
                 spawns:\n    - {{fileID: 5}}\n  - name: b\n    count: {second}\n"
            )
        };
        assert_eq!(
            changed_props(&doc("1", "2"), &doc("7", "2")),
            vec![("waves[0].count".into(), Some("1".into()), Some("7".into()))]
        );
        let scene = UnityScene::parse(&doc("1", "2"));
        let props = &scene.docs["1"].props;
        assert_eq!(props["waves[1].count"].value, "2");
        assert_eq!(props["waves[0].spawns[0]"].value, "{fileID: 5}");
    }

    #[test]
    fn overrides_of_one_property_on_different_objects_stay_apart() {
        let doc = |first: &str| {
            format!(
                "--- !u!1001 &50\nPrefabInstance:\n  m_Modification:\n    m_Modifications:\n    \
                 - target: {{fileID: 1, guid: aa, type: 3}}\n      propertyPath: m_IsActive\n      \
                 value: {first}\n      objectReference: {{fileID: 0}}\n    \
                 - target: {{fileID: 2, guid: aa, type: 3}}\n      propertyPath: m_IsActive\n      \
                 value: 1\n      objectReference: {{fileID: 0}}\n"
            )
        };
        assert_eq!(
            changed_props(&doc("1"), &doc("0")),
            vec![(
                "override:m_IsActive @1:aa".into(),
                Some("1".into()),
                Some("0".into())
            )]
        );
    }

    #[test]
    fn wrapped_strings_are_read_whole() {
        let doc = |tail: &str| {
            format!(
                "--- !u!114 &1\nMonoBehaviour:\n  m_text: 'A long line that Unity wraps\n    \
                 onto {tail}'\n  m_fontSize: 12\n  m_plain: first part\n    second part\n"
            )
        };
        assert_eq!(
            changed_props(&doc("two lines"), &doc("three lines")),
            vec![(
                "m_text".into(),
                Some("'A long line that Unity wraps onto two lines'".into()),
                Some("'A long line that Unity wraps onto three lines'".into())
            )]
        );
        let scene = UnityScene::parse(&doc("x"));
        assert_eq!(scene.docs["1"].props["m_fontSize"].value, "12");
        assert_eq!(
            scene.docs["1"].props["m_plain"].value,
            "first part second part"
        );
    }

    #[test]
    fn multiline_quoted_scalars_handle_escaped_quotes_linearly() {
        let single = "--- !u!114 &1\nMonoBehaviour:\n  m_single: 'Don''t\n    stop ''here''\n    yet'\n  m_after: 1\n";
        let double = "--- !u!114 &2\nMonoBehaviour:\n  m_double: \"Line \\\"one\\\"\n    and \\\"two\\\"\n    end\"\n  m_after: 2\n";
        let s1 = UnityScene::parse(single);
        assert_eq!(
            s1.docs["1"].props["m_single"].value,
            "'Don''t stop ''here'' yet'"
        );
        assert_eq!(s1.docs["1"].props["m_after"].value, "1");
        let s2 = UnityScene::parse(double);
        assert_eq!(
            s2.docs["2"].props["m_double"].value,
            "\"Line \\\"one\\\" and \\\"two\\\" end\""
        );
        assert_eq!(s2.docs["2"].props["m_after"].value, "2");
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
