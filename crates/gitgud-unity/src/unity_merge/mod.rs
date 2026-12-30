mod draft;
mod engine;
mod inputs;
mod names;
mod objects;
#[cfg(test)]
mod tests;
pub(crate) mod tree;

use std::sync::Arc;

use serde::{Deserialize, Serialize};

pub use draft::{draft_merge, set_draft};
use engine::{Engine, RawRow};
pub use engine::{RowKind, Source};
pub use inputs::{MergeOffer, MissingObject, conflict_merge, conflict_merged, offer};
use names::Names;

use crate::integrity::{UnityIntegrityIssue, check_file_integrity};
use crate::repo::Error;
use crate::unity_yaml::GuidIndex;

/// One change in a property merge (R9): a value, an object added or deleted, or a list order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct MergeRow {
    pub id: String,
    pub kind: RowKind,
    pub source: Source,
    pub file_id: String,
    pub object_path: String,
    pub component: String,
    pub property: String,
    pub base: Option<String>,
    pub yours: Option<String>,
    pub theirs: Option<String>,
    /// The values as written in the file, for editing (E).
    pub yours_raw: Option<String>,
    pub theirs_raw: Option<String>,
    pub editable: bool,
    /// Object rows: what each side did to it. Order rows: the list read each way.
    pub yours_detail: Vec<String>,
    pub theirs_detail: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PropertyMerge {
    pub path: String,
    /// Clashes first, then every one-sided change in file order.
    pub rows: Vec<MergeRow>,
    pub yours: usize,
    pub theirs: usize,
    pub clashes: usize,
    pub objects: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum PickChoice {
    Yours,
    Theirs,
    Custom,
}

/// The user's choice for one row; rows without one keep the side that changed them.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RowPick {
    pub id: String,
    pub choice: PickChoice,
    pub value: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct MergedFile {
    pub text: String,
    /// Clashes still without a pick (the text keeps yours for them).
    pub unresolved: usize,
    pub issues: Vec<UnityIntegrityIssue>,
}

/// A merge's state without its text: what's left to pick, what the check found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct MergeCheck {
    pub unresolved: usize,
    pub issues: Vec<UnityIntegrityIssue>,
}

pub(crate) struct Parsed {
    b: tree::File,
    o: tree::File,
    t: tree::File,
}

pub(crate) struct CachedMergeStages {
    pub path: String,
    pub stage_oids: [Option<gix::ObjectId>; 3],
    pub lfs: bool,
    pub parsed: Arc<Parsed>,
}

#[derive(Default)]
pub(crate) struct MergeStagesCache(pub Vec<Arc<CachedMergeStages>>);

pub(crate) fn parse(path: &str, base: &str, ours: &str, theirs: &str) -> Result<Parsed, Error> {
    let one = |text: &str, which: &str| {
        tree::parse_exact(text)
            .map_err(|e| Error::Refused(format!("{path}: can't merge {which} by property: {e}")))
    };
    Ok(Parsed {
        b: one(base, "the common version")?,
        o: one(ours, "yours")?,
        t: one(theirs, "theirs")?,
    })
}

/// A value typed into the table, as one YAML scalar Unity reads back as typed:
/// single-quoted (as Unity writes) when it would otherwise read as something
/// else (`Boss: Phase 2`, `#2`, `a, b` inside `{x: …}`). A value typed already
/// quoted stays as it is; numbers like `-1.5` stay plain.
fn yaml_scalar(typed: &str) -> String {
    if tree::is_balanced_quoted(typed, '\'')
        || tree::is_balanced_quoted(typed, '"')
        || is_balanced_flow(typed)
    {
        return typed.to_owned();
    }
    let indicator_then_space = |c: char| {
        typed
            .strip_prefix(c)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
    };
    let needs_quotes = typed.contains(": ")
        || typed.contains(" #")
        || typed.ends_with(':')
        || typed.contains(['{', '}', '[', ']', ','])
        || typed.starts_with(['#', '&', '*', '!', '|', '>', '\'', '"', '%', '@', '`'])
        || ['-', '?', ':'].into_iter().any(indicator_then_space)
        || typed != typed.trim();
    if needs_quotes {
        format!("'{}'", typed.replace('\'', "''"))
    } else {
        typed.to_owned()
    }
}

fn is_balanced_flow(s: &str) -> bool {
    let bytes = s.as_bytes();
    let Some((&first, &last)) = bytes.first().zip(bytes.last()) else {
        return false;
    };
    if !matches!((first, last), (b'{', b'}') | (b'[', b']')) {
        return false;
    }
    let mut stack = Vec::new();
    let mut quote: Option<u8> = None;
    let mut chars = s.bytes().peekable();
    let mut i = 0usize;
    while let Some(b) = chars.next() {
        i += 1;
        if let Some(q) = quote {
            if q == b'"' && b == b'\\' {
                if chars.next().is_some() {
                    i += 1;
                }
            } else if b == q {
                if q == b'\'' && chars.peek() == Some(&b'\'') {
                    chars.next();
                    i += 1;
                } else {
                    quote = None;
                }
            }
            continue;
        }
        match b {
            b'\'' | b'"' => quote = Some(b),
            b'{' | b'[' => stack.push(b),
            b'}' => {
                if stack.pop() != Some(b'{') {
                    return false;
                }
                if stack.is_empty() && i != bytes.len() {
                    return false;
                }
            }
            b']' => {
                if stack.pop() != Some(b'[') {
                    return false;
                }
                if stack.is_empty() && i != bytes.len() {
                    return false;
                }
            }
            _ => {}
        }
    }
    quote.is_none() && stack.is_empty()
}

fn collect_rows(p: &Parsed) -> Vec<RawRow> {
    let groups = objects::groups(&p.b, &p.o, &p.t);
    let mut engine = Engine::collect();
    engine.merge(&p.b, &p.o, &p.t, groups);
    engine.rows
}

/// The counts of [`analyze_parsed`] (yours, theirs, clashes, objects), without naming
/// every row: the side picker's offer only shows these.
pub(crate) fn counts_parsed(parsed: &Parsed) -> (usize, usize, usize, usize) {
    let raw = collect_rows(parsed);
    let count = |s: Source| raw.iter().filter(|r| r.source == s).count();
    (
        count(Source::Yours),
        count(Source::Theirs),
        count(Source::Clash),
        raw.iter().filter(|r| r.kind == RowKind::Object).count(),
    )
}

/// Every change between the common version and each side of a conflicted Unity YAML file.
pub(crate) fn analyze_parsed(parsed: &Parsed, path: &str, guids: &GuidIndex) -> PropertyMerge {
    let raw = collect_rows(parsed);
    let names = Names::new(parsed, guids);
    let mut rows: Vec<MergeRow> = raw.iter().map(|r| names.row(r)).collect();
    rows.sort_by_key(|r| r.source != Source::Clash);
    let count = |s: Source| rows.iter().filter(|r| r.source == s).count();
    PropertyMerge {
        path: path.to_owned(),
        yours: count(Source::Yours),
        theirs: count(Source::Theirs),
        clashes: count(Source::Clash),
        objects: rows.iter().filter(|r| r.kind == RowKind::Object).count(),
        rows,
    }
}

#[cfg(test)]
fn analyze(
    path: &str,
    base: &str,
    ours: &str,
    theirs: &str,
    guids: &GuidIndex,
) -> Result<PropertyMerge, Error> {
    let parsed = parse(path, base, ours, theirs)?;
    Ok(analyze_parsed(&parsed, path, guids))
}

/// The merged text for `picks`, with the integrity check run on it.
///
/// # Errors
/// [`Error::Refused`] for a pick that names no row (the file changed), or an edit on a
/// row that can't be edited.
pub(crate) fn merge_parsed(
    path: &str,
    parsed: &Parsed,
    picks: &[RowPick],
    guids: &GuidIndex,
) -> Result<MergedFile, Error> {
    let groups = objects::groups(&parsed.b, &parsed.o, &parsed.t);
    let mut engine = Engine::with_picks(path, picks);
    let file = engine.merge(&parsed.b, &parsed.o, &parsed.t, groups);
    let unresolved = engine.finish_picks()?;
    let text = tree::emit(&file);
    let issues = check_file_integrity(path, &text, guids);
    Ok(MergedFile {
        text,
        unresolved,
        issues,
    })
}

#[cfg(test)]
fn merge(
    path: &str,
    base: &str,
    ours: &str,
    theirs: &str,
    picks: &[RowPick],
    guids: &GuidIndex,
) -> Result<MergedFile, Error> {
    let parsed = parse(path, base, ours, theirs)?;
    merge_parsed(path, &parsed, picks, guids)
}
