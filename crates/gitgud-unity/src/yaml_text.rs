pub(crate) fn is_zero_ref(s: &str) -> bool {
    let trimmed = s.trim();
    trimmed == "{fileID: 0}" || trimmed == "{fileID:0}"
}

/// The `fileID` and `guid` of a reference written `{fileID: …, guid: …}`.
pub(crate) fn parse_inline_ref(raw: &str) -> Option<(String, Option<String>)> {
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

/// Whether a quoted scalar is still open after `text`, read from inside the quotes.
pub(crate) fn still_open(text: &str, quote: char, inside: bool) -> bool {
    let mut inside = inside;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if !inside {
            continue;
        }
        if quote == '"' && c == '\\' {
            chars.next();
        } else if c == quote {
            if quote == '\'' && chars.peek() == Some(&'\'') {
                chars.next();
            } else {
                inside = false;
            }
        }
    }
    inside
}

pub(crate) fn class_name(id: u32) -> &'static str {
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
