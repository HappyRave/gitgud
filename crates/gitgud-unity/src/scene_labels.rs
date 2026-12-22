use std::collections::HashSet;

use crate::unity_meta::GuidIndex;
use crate::unity_scan::{class_name, parse_inline_ref};

const GAME_OBJECT: u32 = 1;
const TRANSFORM: u32 = 4;
const MONO_BEHAVIOUR: u32 = 114;
const RECT_TRANSFORM: u32 = 224;
const PREFAB_INSTANCE: u32 = 1001;

/// How many parents an object's path climbs through at most.
const MAX_DEPTH: usize = 64;

/// What a document of a scene or prefab says about its own name. The references are
/// fileIDs in the same file.
#[derive(Clone, Copy)]
pub(crate) struct DocLabel<'a> {
    pub file_id: &'a str,
    pub class_id: u32,
    pub root_type: &'a str,
    pub name: Option<&'a str>,
    pub game_object: Option<&'a str>,
    pub father: Option<&'a str>,
    pub transform_parent: Option<&'a str>,
    pub script_guid: Option<&'a str>,
}

impl DocLabel<'_> {
    pub(crate) fn is_transform(&self) -> bool {
        matches!(self.class_id, TRANSFORM | RECT_TRANSFORM)
    }

    fn component(&self, guids: &GuidIndex) -> String {
        if self.class_id == MONO_BEHAVIOUR {
            return self
                .script_guid
                .and_then(|guid| guids.script_name(guid))
                .unwrap_or_else(|| "MonoBehaviour".into());
        }
        if self.root_type.is_empty() {
            class_name(self.class_id).to_owned()
        } else {
            self.root_type.to_owned()
        }
    }
}

/// A parsed scene or prefab, whose documents can be named by their place in the hierarchy.
pub(crate) trait SceneLabels {
    fn label(&self, file_id: &str) -> Option<DocLabel<'_>>;

    /// The Transform of a GameObject.
    fn transform_of(&self, game_object: &str) -> Option<&str>;

    /// `(object path, component name)` of document `&file_id`.
    fn labels_for(&self, file_id: &str, guids: &GuidIndex) -> (String, String) {
        let Some(doc) = self.label(file_id) else {
            return (format!("&{file_id}"), "Object".into());
        };
        let component = doc.component(guids);
        if doc.class_id == PREFAB_INSTANCE {
            return (prefab_instance_path(self, &doc), component);
        }
        let transform = if doc.is_transform() {
            Some(doc.file_id)
        } else if doc.class_id == GAME_OBJECT {
            self.transform_of(doc.file_id)
        } else {
            doc.game_object.and_then(|go| self.transform_of(go))
        };
        let path = transform
            .and_then(|id| transform_path(self, id))
            .or_else(|| doc.name.map(str::to_owned))
            .unwrap_or_else(|| format!("{component} (&{file_id})"));
        (path, component)
    }

    /// `raw` as people read it: a reference by the asset or object it points at.
    fn format_value(&self, raw: &str, guids: &GuidIndex) -> String {
        let raw = raw.trim();
        match parse_inline_ref(raw) {
            Some((_, Some(guid))) => guids.resolve_guid(&guid).unwrap_or(raw).to_owned(),
            Some((id, None)) if id == "0" => "None".to_owned(),
            Some((id, None)) => match self.label(&id) {
                Some(doc) => {
                    let (path, component) = self.labels_for(&id, guids);
                    if doc.class_id == GAME_OBJECT {
                        path
                    } else {
                        format!("{path} ({component})")
                    }
                }
                None => raw.to_owned(),
            },
            None => raw.to_owned(),
        }
    }
}

fn prefab_instance_path(scene: &(impl SceneLabels + ?Sized), doc: &DocLabel<'_>) -> String {
    let parent = doc
        .transform_parent
        .and_then(|id| transform_path(scene, id));
    match (parent, doc.name) {
        (Some(p), Some(n)) => format!("{p} / {n}"),
        (Some(p), None) => format!("{p} / PrefabInstance"),
        (None, Some(n)) => n.to_owned(),
        (None, None) => format!("PrefabInstance (&{})", doc.file_id),
    }
}

/// The names from the root down to the object of Transform `start`.
fn transform_path(scene: &(impl SceneLabels + ?Sized), start: &str) -> Option<String> {
    let mut parts = Vec::new();
    let mut visited = HashSet::new();
    let mut next = scene.label(start);
    while let Some(transform) = next.filter(DocLabel::is_transform) {
        if parts.len() == MAX_DEPTH || !visited.insert(transform.file_id) {
            break;
        }
        let name = transform
            .game_object
            .and_then(|go| scene.label(go))
            .filter(|go| go.class_id == GAME_OBJECT)
            .and_then(|go| go.name);
        parts.push(name.map_or_else(|| format!("&{}", transform.file_id), str::to_owned));
        next = transform.father.and_then(|id| scene.label(id));
    }
    parts.reverse();
    (!parts.is_empty()).then(|| parts.join(" / "))
}
