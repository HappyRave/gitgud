use crate::unity_scan::{is_zero_ref, parse_inline_ref};

/// One `m_Modifications` entry of a PrefabInstance, fed key by key.
#[derive(Default)]
pub(crate) struct PrefabOverride {
    target: Option<String>,
    guid: Option<String>,
    path: Option<String>,
    value: Option<String>,
    object: Option<String>,
}

/// What a [`PrefabOverride`] sets.
pub(crate) struct OverriddenProp {
    /// `override:<propertyPath> @<target fileID>`: one prefab instance overrides
    /// the same property on many of its objects.
    pub key: String,
    pub value: String,
    pub is_name: bool,
}

impl PrefabOverride {
    pub(crate) fn feed(&mut self, key: &str, value: String) {
        match key {
            "target" => {
                if let Some((fid, guid)) = parse_inline_ref(&value) {
                    self.target = Some(fid);
                    self.guid = guid;
                }
            }
            "propertyPath" => self.path = Some(value),
            "value" => self.value = Some(value),
            "objectReference" => self.object = Some(value),
            _ => {}
        }
    }

    /// `None` when it names no property or sets nothing.
    pub(crate) fn resolve(self) -> Option<OverriddenProp> {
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
        let key = match &self.guid {
            Some(g) => format!("override:{path} @{target}:{g}"),
            None => format!("override:{path} @{target}"),
        };
        Some(OverriddenProp {
            key,
            value,
            is_name: path == "m_Name",
        })
    }
}
