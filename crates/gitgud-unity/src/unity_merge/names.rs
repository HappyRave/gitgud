use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use super::engine::{self, RawRow, RowKind};
use super::objects::{Group, GroupKind, ref_in};
use super::tree::{Doc, File, Map, Scalar, Seq, Val};
use super::{MergeRow, Parsed};
use crate::prefab_override::{OverriddenProp, PrefabOverride};
use crate::scene_labels::{DocLabel, SceneLabels};
use crate::unity_yaml::GuidIndex;
use crate::yaml_text::parse_inline_ref;

#[derive(Clone, Copy)]
enum At {
    Base = 0,
    Yours = 1,
    Theirs = 2,
}

struct DocMeta<'a> {
    doc: &'a Doc,
    root_type: &'a str,
    name_hint: Option<String>,
    game_object_ref: Option<String>,
    father_ref: Option<String>,
    transform_parent_ref: Option<String>,
    script_guid: Option<String>,
}

struct SceneIndex<'a> {
    file: &'a File,
    docs: HashMap<&'a str, DocMeta<'a>>,
    go_to_transform: HashMap<String, &'a str>,
}

fn scalar_text(s: &Scalar) -> String {
    let head = s.head.trim();
    if head.is_empty() {
        return String::new();
    }
    let mut value = head.to_owned();
    for line in &s.cont {
        let text = line.trim();
        if text.is_empty() {
            value.push('\n');
        } else {
            if !value.ends_with('\n') {
                value.push(' ');
            }
            value.push_str(text);
        }
    }
    value
}

/// What the entries of an `m_Modifications` list set.
fn overrides(list: &Seq) -> impl Iterator<Item = OverriddenProp> {
    list.items.iter().filter_map(|item| {
        let Val::Map(entry) = item else {
            return None;
        };
        let mut out = PrefabOverride::default();
        for (key, val) in &entry.entries {
            if let Val::Scalar(s) = val {
                let text = scalar_text(s);
                if !text.is_empty() {
                    out.feed(key, text);
                }
            }
        }
        out.resolve()
    })
}

/// The `{fileID, guid}` of `key`.
fn find_ref(map: &Map, key: &str) -> Option<(String, Option<String>)> {
    match map.get(key)? {
        Val::Scalar(s) => parse_inline_ref(&scalar_text(s)),
        _ => None,
    }
}

/// The document of the same file `key` points at.
fn find_local_ref(map: &Map, key: &str) -> Option<String> {
    find_ref(map, key).and_then(|(fid, guid)| (guid.is_none() && fid != "0").then_some(fid))
}

fn find_first_m_name(map: &Map, in_modifications: bool) -> Option<String> {
    for (k, v) in &map.entries {
        let is_mods = in_modifications || k == "m_Modifications";
        match v {
            Val::Scalar(s) if !in_modifications && k == "m_Name" => {
                let text = scalar_text(s);
                if !text.is_empty() {
                    return Some(text);
                }
            }
            Val::Scalar(_) => {}
            Val::Map(m) => {
                if let Some(found) = find_first_m_name(m, is_mods) {
                    return Some(found);
                }
            }
            Val::Seq(seq) => {
                for item in &seq.items {
                    if let Val::Map(m) = item
                        && let Some(found) = find_first_m_name(m, is_mods)
                    {
                        return Some(found);
                    }
                }
            }
        }
    }
    None
}

fn find_prefab_m_name(map: &Map) -> Option<String> {
    let Some(Val::Map(modification)) = map.get("m_Modification") else {
        return None;
    };
    let Some(Val::Seq(list)) = modification.get("m_Modifications") else {
        return None;
    };
    overrides(list)
        .find(|o| o.is_name && !o.value.is_empty())
        .map(|o| o.value)
}

fn flatten(val: &Val, key: String, out: &mut BTreeMap<String, String>) {
    match val {
        Val::Scalar(s) => {
            let text = scalar_text(s);
            if !text.is_empty() {
                out.insert(key, text);
            }
        }
        Val::Map(m) => {
            for (k, v) in &m.entries {
                flatten(v, format!("{key}.{k}"), out);
            }
        }
        Val::Seq(seq) => {
            for (i, item) in seq.items.iter().enumerate() {
                flatten(item, format!("{key}[{i}]"), out);
            }
        }
    }
}

fn flatten_doc_props(doc: &Doc) -> BTreeMap<String, String> {
    let mut props = BTreeMap::new();
    for (key, val) in &doc.body.entries {
        let Val::Map(modification) = val else {
            flatten(val, key.clone(), &mut props);
            continue;
        };
        if doc.class_id != 1001 || key != "m_Modification" {
            flatten(val, key.clone(), &mut props);
            continue;
        }
        for (k, v) in &modification.entries {
            match v {
                Val::Seq(list) if k == "m_Modifications" => {
                    props.extend(overrides(list).map(|o| (o.key, o.value)));
                }
                _ => flatten(v, format!("{key}.{k}"), &mut props),
            }
        }
    }
    props
}

impl<'a> SceneIndex<'a> {
    fn build(file: &'a File) -> Self {
        let mut docs = HashMap::with_capacity(file.docs.len());
        let mut go_to_transform = HashMap::new();
        for doc in &file.docs {
            let mut name_hint = find_first_m_name(&doc.body, false);
            if doc.class_id == 1001 {
                name_hint = name_hint.or_else(|| find_prefab_m_name(&doc.body));
            }
            let meta = DocMeta {
                doc,
                root_type: doc.root.trim().trim_end_matches(':'),
                name_hint,
                game_object_ref: find_local_ref(&doc.body, "m_GameObject"),
                father_ref: find_local_ref(&doc.body, "m_Father"),
                transform_parent_ref: match doc.body.get("m_Modification") {
                    Some(Val::Map(m)) => find_local_ref(m, "m_TransformParent"),
                    _ => None,
                },
                script_guid: find_ref(&doc.body, "m_Script").and_then(|(_, guid)| guid),
            };
            if let Some(go) = &meta.game_object_ref
                && meta.label().is_transform()
            {
                go_to_transform.insert(go.clone(), doc.id.as_str());
            }
            docs.insert(doc.id.as_str(), meta);
        }
        Self {
            file,
            docs,
            go_to_transform,
        }
    }
}

impl DocMeta<'_> {
    fn label(&self) -> DocLabel<'_> {
        DocLabel {
            file_id: &self.doc.id,
            class_id: self.doc.class_id,
            root_type: self.root_type,
            name: self.name_hint.as_deref(),
            game_object: self.game_object_ref.as_deref(),
            father: self.father_ref.as_deref(),
            transform_parent: self.transform_parent_ref.as_deref(),
            script_guid: self.script_guid.as_deref(),
        }
    }
}

impl SceneLabels for SceneIndex<'_> {
    fn label(&self, file_id: &str) -> Option<DocLabel<'_>> {
        self.docs.get(file_id).map(DocMeta::label)
    }

    fn transform_of(&self, game_object: &str) -> Option<&str> {
        self.go_to_transform.get(game_object).copied()
    }
}

/// Turns the engine's ids and raw values into the names the table shows.
pub(crate) struct Names<'a> {
    scenes: [SceneIndex<'a>; 3],
    guids: &'a GuidIndex,
}

impl<'a> Names<'a> {
    pub(crate) fn new(parsed: &'a Parsed, guids: &'a GuidIndex) -> Self {
        Self {
            scenes: [
                SceneIndex::build(&parsed.b),
                SceneIndex::build(&parsed.o),
                SceneIndex::build(&parsed.t),
            ],
            guids,
        }
    }

    fn scene_with(&self, id: &str, prefer: At) -> &SceneIndex<'a> {
        let order = match prefer {
            At::Base => [0, 1, 2],
            At::Yours => [1, 2, 0],
            At::Theirs => [2, 1, 0],
        };
        order
            .iter()
            .map(|i| &self.scenes[*i])
            .find(|s| s.docs.contains_key(id))
            .unwrap_or(&self.scenes[prefer as usize])
    }

    fn display(&self, raw: Option<&String>, at: At) -> Option<String> {
        raw.map(|v| self.scenes[at as usize].format_value(v, self.guids))
    }

    /// A list item or reference by the name of what it points at.
    fn item(&self, raw: &str) -> String {
        match ref_in(raw) {
            Some(id) if !raw.contains("guid:") => {
                let scene = self.scene_with(&id, At::Yours);
                if let Some(meta) = scene.docs.get(id.as_str()) {
                    let (path, comp) = scene.labels_for(&id, self.guids);
                    if meta.doc.class_id == 1
                        || matches!(comp.as_str(), "Transform" | "RectTransform")
                    {
                        return path;
                    }
                    return format!("{path} ({comp})");
                }
                raw.to_owned()
            }
            _ => self.scenes[1].format_value(raw, self.guids),
        }
    }

    pub(crate) fn row(&self, r: &RawRow) -> MergeRow {
        let mut row = MergeRow {
            id: r.id.clone(),
            kind: r.kind,
            source: r.source,
            file_id: r.file_id.clone(),
            object_path: String::new(),
            component: String::new(),
            property: r.label.clone(),
            base: None,
            yours: None,
            theirs: None,
            yours_raw: None,
            theirs_raw: None,
            editable: r.editable,
            yours_detail: Vec::new(),
            theirs_detail: Vec::new(),
        };
        let prefer = match &r.group {
            Some(g) if g.kind == GroupKind::Deleted => At::Base,
            Some(g) if g.side == engine::Side::Theirs => At::Theirs,
            _ => At::Yours,
        };
        if r.file_id.is_empty() {
            row.object_path = "(file)".into();
        } else {
            let (path, comp) = self
                .scene_with(&r.file_id, prefer)
                .labels_for(&r.file_id, self.guids);
            row.object_path = path;
            row.component = comp;
        }
        match r.kind {
            RowKind::Value => {
                if r.id.contains("m_Modifications[") {
                    for field in [".value", ".objectReference"] {
                        if let Some(p) = row.property.strip_suffix(field) {
                            row.property = p.to_owned();
                        }
                    }
                }
                let is_ref_list = r.id.contains("[{") && !r.id.contains("m_Modifications[");
                if is_ref_list {
                    row.base = r.base.as_deref().map(|v| self.item(v));
                    row.yours = r.yours.as_deref().map(|v| self.item(v));
                    row.theirs = r.theirs.as_deref().map(|v| self.item(v));
                } else {
                    row.base = self.display(r.base.as_ref(), At::Base);
                    row.yours = self.display(r.yours.as_ref(), At::Yours);
                    row.theirs = self.display(r.theirs.as_ref(), At::Theirs);
                }
                row.yours_raw.clone_from(&r.yours);
                row.theirs_raw.clone_from(&r.theirs);
            }
            RowKind::Order => {
                row.yours = Some("yours first".into());
                row.theirs = Some("theirs first".into());
                row.yours_detail = r.yours_order.iter().map(|v| self.item(v)).collect();
                row.theirs_detail = r.theirs_order.iter().map(|v| self.item(v)).collect();
            }
            RowKind::Object => {
                if let Some(g) = &r.group {
                    self.object(g, &mut row);
                }
            }
        }
        row
    }

    fn object(&self, g: &Group, row: &mut MergeRow) {
        let at = match g.side {
            engine::Side::Yours => At::Yours,
            engine::Side::Theirs => At::Theirs,
        };
        let counted = |scene: &SceneIndex<'_>| {
            let objects = g
                .members
                .iter()
                .filter(|m| {
                    scene
                        .docs
                        .get(m.as_str())
                        .is_some_and(|d| matches!(d.doc.class_id, 1 | 1001))
                })
                .count();
            let comps = g
                .members
                .iter()
                .filter(|m| scene.docs.contains_key(m.as_str()))
                .count()
                - objects;
            let plural = |n: usize, w: &str| format!("{n} {w}{}", if n == 1 { "" } else { "s" });
            match (objects, comps) {
                (0, c) => plural(c, "component"),
                (o, 0) => plural(o, "object"),
                (o, c) => format!("{}, {}", plural(o, "object"), plural(c, "component")),
            }
        };
        let (mine, other) = match g.side {
            engine::Side::Yours => (&mut row.yours, &mut row.theirs),
            engine::Side::Theirs => (&mut row.theirs, &mut row.yours),
        };
        match g.kind {
            GroupKind::Added => {
                *mine = Some(format!("added: {}", counted(&self.scenes[at as usize])));
            }
            GroupKind::Deleted => {
                row.base = Some(counted(&self.scenes[0]));
                *mine = Some("deleted".into());
                *other = Some(if g.other_changes == 0 {
                    "unchanged".into()
                } else {
                    format!(
                        "kept, {} change{}",
                        g.other_changes,
                        if g.other_changes == 1 { "" } else { "s" }
                    )
                });
                if g.other_changes > 0 {
                    let other_at = match g.side {
                        engine::Side::Yours => At::Theirs,
                        engine::Side::Theirs => At::Yours,
                    };
                    let detail = self.changes(g, other_at);
                    match g.side {
                        engine::Side::Yours => row.theirs_detail = detail,
                        engine::Side::Theirs => row.yours_detail = detail,
                    }
                }
            }
            GroupKind::Both => {
                row.yours = Some("added".into());
                row.theirs = Some("added differently".into());
            }
        }
    }

    /// What side `at` changed or added among a deleted object's docs.
    fn changes(&self, g: &Group, at: At) -> Vec<String> {
        let base = &self.scenes[0];
        let other = &self.scenes[at as usize];
        let members: HashSet<&str> = g.members.iter().map(String::as_str).collect();
        let mut out = Vec::new();
        for doc in &other.file.docs {
            if !members.contains(doc.id.as_str()) {
                continue;
            }
            let (object_path, component) = other.labels_for(&doc.id, self.guids);
            match base.docs.get(doc.id.as_str()) {
                None => {
                    if component == "GameObject" {
                        out.push(format!("+ {object_path}"));
                    } else {
                        out.push(format!("+ {object_path} › {component}"));
                    }
                }
                Some(b_meta) => {
                    let b_props = flatten_doc_props(b_meta.doc);
                    let o_props = flatten_doc_props(doc);
                    let all_props: BTreeSet<&String> =
                        b_props.keys().chain(o_props.keys()).collect();
                    for prop in all_props {
                        let bv = b_props.get(prop);
                        let ov = o_props.get(prop);
                        if bv == ov {
                            continue;
                        }
                        let before_display = bv.map(|v| base.format_value(v, self.guids));
                        let after_display = ov.map(|v| other.format_value(v, self.guids));
                        out.push(format!(
                            "{component} › {prop}: {} → {}",
                            before_display.as_deref().unwrap_or("—"),
                            after_display.as_deref().unwrap_or("—"),
                        ));
                    }
                }
            }
        }
        out
    }
}
