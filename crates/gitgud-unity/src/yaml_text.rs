use std::ops::Range;

/// One `--- !u!<class_id> &<file_id>[ stripped]` document sliced zero-copy from Unity YAML.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RawUnityDoc<'a> {
    pub class_id: u32,
    pub file_id: &'a str,
    pub stripped: bool,
    pub doc_range: Range<usize>,
    pub body_range: Range<usize>,
}

/// Parses a `--- !u!<class_id> &<file_id>[ stripped]` header line without allocating.
pub(crate) fn parse_doc_header_ref(line: &str) -> Option<(u32, &str, bool)> {
    let rest = line.strip_prefix("--- !u!")?;
    let (class_str, after_class) = rest.split_once(" &")?;
    let class_id = class_str.parse::<u32>().ok()?;
    let mut parts = after_class.split_whitespace();
    let file_id = parts.next()?;
    if file_id.is_empty() {
        return None;
    }
    let stripped = parts.next() == Some("stripped");
    Some((class_id, file_id, stripped))
}

/// Splits multi-document Unity YAML into zero-copy header + body byte ranges.
pub(crate) fn split_unity_docs(text: &str) -> Vec<RawUnityDoc<'_>> {
    let mut docs = Vec::new();
    let mut cur: Option<(u32, &str, bool, usize, usize)> = None;
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim_end_matches(['\n', '\r']);
        if let Some((class_id, file_id, stripped)) = parse_doc_header_ref(trimmed) {
            if let Some((prev_class, prev_id, prev_stripped, doc_start, body_start)) = cur.take() {
                docs.push(RawUnityDoc {
                    class_id: prev_class,
                    file_id: prev_id,
                    stripped: prev_stripped,
                    doc_range: doc_start..at,
                    body_range: body_start..at,
                });
            }
            cur = Some((class_id, file_id, stripped, at, at + line.len()));
        }
        at += line.len();
    }
    if let Some((class_id, file_id, stripped, doc_start, body_start)) = cur {
        docs.push(RawUnityDoc {
            class_id,
            file_id,
            stripped,
            doc_range: doc_start..text.len(),
            body_range: body_start..text.len(),
        });
    }
    docs
}

/// `key: value` or `key:` → `(key, rest after the colon)`.
pub(crate) fn split_entry(content: &str) -> Option<(&str, &str)> {
    if let Some(i) = content.find(": ") {
        return Some((&content[..i], &content[i + 1..]));
    }
    content.strip_suffix(':').map(|k| (k, ""))
}

pub(crate) fn looks_like_entry(s: &str) -> bool {
    let Some(first) = s.chars().next() else {
        return false;
    };
    if "{['\"&*!|>%@`".contains(first) {
        return false;
    }
    split_entry(s).is_some_and(|(k, _)| !k.is_empty() && !k.contains(' '))
}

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
