use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use super::engine::{self, RawRow, RowKind};
use super::objects::{Group, GroupKind, ref_in};
use super::tree::{Doc, File, Map, Scalar, Val};
use super::{MergeRow, Parsed};
use crate::unity_scan::{class_name, is_zero_ref, parse_inline_ref};
use crate::unity_yaml::GuidIndex;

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
    transform_parent_ref: Option<String>,
    script_guid: Option<String>,
}

struct SceneIndex<'a> {
    file: &'a File,
    docs: HashMap<&'a str, DocMeta<'a>>,
    game_object_names: HashMap<&'a str, String>,
    transforms: HashMap<&'a str, (Option<String>, Option<String>)>,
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

#[derive(Default)]
struct ModOverride {
    target: Option<String>,
    guid: Option<String>,
    path: Option<String>,
    value: Option<String>,
    object: Option<String>,
}

impl ModOverride {
    fn from_map(map: &Map) -> Self {
        let mut out = Self::default();
        for (k, v) in &map.entries {
            let Val::Scalar(s) = v else {
                continue;
            };
            let text = scalar_text(s);
            if text.is_empty() {
                continue;
            }
            match k.as_str() {
                "target" => {
                    if let Some((fid, guid)) = parse_inline_ref(&text) {
                        out.target = Some(fid);
                        out.guid = guid;
                    }
                }
                "propertyPath" => out.path = Some(text),
                "value" => out.value = Some(text),
                "objectReference" => out.object = Some(text),
                _ => {}
            }
        }
        out
    }

    fn resolve(self) -> Option<(String, String, bool)> {
        let path = self.path?;
        let value = match (self.value, self.object) {
            (Some(v), Some(o)) if !is_zero_ref(&o) => {
                if v.is_empty() {
                    o
                } else {
                    format!("{v} / {o}")
                }
            }
            (Some(v), _) => v,
            (None, Some(o)) => o,
            (None, None) => return None,
        };
        let target = self.target.as_deref().unwrap_or("?");
        let prop_key = match &self.guid {
            Some(g) => format!("override:{path} @{target}:{g}"),
            None => format!("override:{path} @{target}"),
        };
        Some((prop_key, value, path == "m_Name"))
    }
}

fn find_scalar(map: &Map, key: &str) -> Option<String> {
    match map.get(key)? {
        Val::Scalar(s) => {
            let text = scalar_text(s);
            (!text.is_empty()).then_some(text)
        }
        _ => None,
    }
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
    let Some(Val::Seq(seq)) = modification.get("m_Modifications") else {
        return None;
    };
    for item in &seq.items {
        let Val::Map(m) = item else {
            continue;
        };
        if let Some((_, val, is_name)) = ModOverride::from_map(m).resolve()
            && is_name
            && !val.is_empty()
        {
            return Some(val);
        }
    }
    None
}

fn flatten_map(map: &Map, prefix: &str, out: &mut BTreeMap<String, String>) {
    for (key, val) in &map.entries {
        let full_key = if prefix.is_empty() {
            key.clone()
        } else {
            format!("{prefix}.{key}")
        };
        match val {
            Val::Scalar(s) => {
                let text = scalar_text(s);
                if !text.is_empty() {
                    out.insert(full_key, text);
                }
            }
            Val::Map(m) => flatten_map(m, &full_key, out),
            Val::Seq(seq) => flatten_seq(seq, &full_key, out),
        }
    }
}

fn flatten_seq(seq: &super::tree::Seq, prefix: &str, out: &mut BTreeMap<String, String>) {
    for (idx, item) in seq.items.iter().enumerate() {
        let item_key = format!("{prefix}[{idx}]");
        match item {
            Val::Scalar(s) => {
                let text = scalar_text(s);
                if !text.is_empty() {
                    out.insert(item_key, text);
                }
            }
            Val::Map(m) => flatten_map(m, &item_key, out),
            Val::Seq(inner) => flatten_seq(inner, &item_key, out),
        }
    }
}

fn flatten_doc_props(doc: &Doc) -> BTreeMap<String, String> {
    let mut props = BTreeMap::new();
    for (key, val) in &doc.body.entries {
        if doc.class_id == 1001
            && key == "m_Modification"
            && let Val::Map(modification) = val
        {
            for (mk, mv) in &modification.entries {
                if mk == "m_Modifications"
                    && let Val::Seq(seq) = mv
                {
                    for item in &seq.items {
                        if let Val::Map(entry) = item
                            && let Some((prop_key, value, _)) =
                                ModOverride::from_map(entry).resolve()
                        {
                            props.insert(prop_key, value);
                        }
                    }
                    continue;
                }
                let full_key = format!("m_Modification.{mk}");
                match mv {
                    Val::Scalar(s) => {
                        let text = scalar_text(s);
                        if !text.is_empty() {
                            props.insert(full_key, text);
                        }
                    }
                    Val::Map(m) => flatten_map(m, &full_key, &mut props),
                    Val::Seq(seq) => flatten_seq(seq, &full_key, &mut props),
                }
            }
            continue;
        }
        match val {
            Val::Scalar(s) => {
                let text = scalar_text(s);
                if !text.is_empty() {
                    props.insert(key.clone(), text);
                }
            }
            Val::Map(m) => flatten_map(m, key, &mut props),
            Val::Seq(seq) => flatten_seq(seq, key, &mut props),
        }
    }
    props
}

impl<'a> SceneIndex<'a> {
    fn build(file: &'a File) -> Self {
        let mut docs = HashMap::with_capacity(file.docs.len());
        let mut game_object_names = HashMap::new();
        let mut transforms = HashMap::new();
        let mut go_to_transform = HashMap::new();

        for doc in &file.docs {
            let root_type = doc.root.trim().trim_end_matches(':');
            let game_object_ref = find_scalar(&doc.body, "m_GameObject")
                .and_then(|v| parse_inline_ref(&v))
                .and_then(|(fid, g)| (g.is_none() && fid != "0").then_some(fid));
            let father_ref = find_scalar(&doc.body, "m_Father")
                .and_then(|v| parse_inline_ref(&v))
                .and_then(|(fid, g)| (g.is_none() && fid != "0").then_some(fid));
            let transform_parent_ref = match doc.body.get("m_Modification") {
                Some(Val::Map(m)) => find_scalar(m, "m_TransformParent")
                    .and_then(|v| parse_inline_ref(&v))
                    .and_then(|(fid, g)| (g.is_none() && fid != "0").then_some(fid)),
                _ => None,
            };
            let script_guid = find_scalar(&doc.body, "m_Script")
                .and_then(|v| parse_inline_ref(&v))
                .and_then(|(_, g)| g);
            let name_hint = if doc.class_id == 1001 {
                find_first_m_name(&doc.body, false).or_else(|| find_prefab_m_name(&doc.body))
            } else {
                find_first_m_name(&doc.body, false)
            };

            if doc.class_id == 1
                && let Some(name) = &name_hint
            {
                game_object_names.insert(doc.id.as_str(), name.clone());
            } else if doc.class_id == 4 || doc.class_id == 224 {
                if let Some(go) = &game_object_ref {
                    go_to_transform.insert(go.clone(), doc.id.as_str());
                }
                transforms.insert(doc.id.as_str(), (game_object_ref.clone(), father_ref));
            }

            docs.insert(
                doc.id.as_str(),
                DocMeta {
                    doc,
                    root_type,
                    name_hint,
                    game_object_ref,
                    transform_parent_ref,
                    script_guid,
                },
            );
        }

        Self {
            file,
            docs,
            game_object_names,
            transforms,
            go_to_transform,
        }
    }

    fn labels_for(&self, file_id: &str, guids: &GuidIndex) -> (String, String) {
        let Some(meta) = self.docs.get(file_id) else {
            return (format!("&{file_id}"), "Object".into());
        };
        let component = self.component_label(meta, guids);
        let obj_path = if meta.doc.class_id == 1001 {
            self.prefab_instance_path(meta)
        } else if let Some(tid) = self.transform_for_doc(meta) {
            self.walk_transform_path(tid)
                .or_else(|| meta.name_hint.clone())
                .unwrap_or_else(|| format!("{component} (&{file_id})"))
        } else if let Some(name) = &meta.name_hint {
            name.clone()
        } else {
            format!("{component} (&{file_id})")
        };
        (obj_path, component)
    }

    fn component_label(&self, meta: &DocMeta<'_>, guids: &GuidIndex) -> String {
        if meta.doc.class_id == 114 {
            if let Some(guid) = &meta.script_guid
                && let Some(script) = guids.script_name(guid)
            {
                return script;
            }
            return "MonoBehaviour".into();
        }
        if !meta.root_type.is_empty() {
            return meta.root_type.to_owned();
        }
        class_name(meta.doc.class_id).to_owned()
    }

    fn prefab_instance_path(&self, meta: &DocMeta<'_>) -> String {
        let overridden_name = meta.name_hint.as_deref();
        let parent_path = meta
            .transform_parent_ref
            .as_deref()
            .and_then(|tid| self.walk_transform_path(tid));
        match (parent_path, overridden_name) {
            (Some(p), Some(n)) => format!("{p} / {n}"),
            (Some(p), None) => format!("{p} / PrefabInstance"),
            (None, Some(n)) => n.to_owned(),
            (None, None) => format!("PrefabInstance (&{})", meta.doc.id),
        }
    }

    fn transform_for_doc(&self, meta: &DocMeta<'a>) -> Option<&'a str> {
        if meta.doc.class_id == 4 || meta.doc.class_id == 224 {
            return Some(meta.doc.id.as_str());
        }
        if meta.doc.class_id == 1 {
            return self.go_to_transform.get(&meta.doc.id).copied();
        }
        meta.game_object_ref
            .as_deref()
            .and_then(|go| self.go_to_transform.get(go).copied())
    }

    fn walk_transform_path(&self, start_transform: &str) -> Option<String> {
        let mut parts = Vec::new();
        let mut visited = HashSet::new();
        let mut cur = Some(start_transform);
        for _ in 0..64 {
            let Some(tid) = cur else {
                break;
            };
            if !visited.insert(tid) {
                break;
            }
            let Some((go_ref, father_ref)) = self.transforms.get(tid) else {
                break;
            };
            let name = go_ref
                .as_deref()
                .and_then(|go| self.game_object_names.get(go))
                .cloned()
                .unwrap_or_else(|| format!("&{tid}"));
            parts.push(name);
            cur = father_ref.as_deref();
        }
        if parts.is_empty() {
            None
        } else {
            parts.reverse();
            Some(parts.join(" / "))
        }
    }

    fn format_value(&self, raw: &str, guids: &GuidIndex) -> String {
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
            if let Some(target_doc) = self.docs.get(fid.as_str()) {
                let (obj_path, comp) = self.labels_for(&fid, guids);
                if target_doc.doc.class_id == 1 {
                    return obj_path;
                }
                return format!("{obj_path} ({comp})");
            }
        }
        trimmed.to_owned()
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
        let mut out = Vec::new();
        for doc in &other.file.docs {
            if !g.members.contains(&doc.id) {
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
                    let mut all_props = BTreeSet::new();
                    all_props.extend(b_props.keys().cloned());
                    all_props.extend(o_props.keys().cloned());
                    for prop in all_props {
                        let bv = b_props.get(&prop);
                        let ov = o_props.get(&prop);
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
