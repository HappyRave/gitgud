use std::collections::{BTreeSet, HashMap};
use std::fmt;

use serde::de::{self, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};

/// Preserves object key order without enabling `serde_json`'s global `preserve_order` feature.
pub enum OrderedJson {
    Null,
    Bool(bool),
    Number(String),
    String(String),
    Array(Vec<OrderedJson>),
    Object(Vec<(String, OrderedJson)>),
}

impl OrderedJson {
    fn is_object(&self) -> bool {
        matches!(self, Self::Object(_))
    }
}

impl fmt::Display for OrderedJson {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Null => f.write_str("null"),
            Self::Bool(b) => write!(f, "{b}"),
            Self::Number(n) => f.write_str(n),
            Self::String(s) => f.write_str(&serde_json::to_string(s).unwrap_or_default()),
            Self::Array(items) => {
                f.write_str("[")?;
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        f.write_str(",")?;
                    }
                    write!(f, "{item}")?;
                }
                f.write_str("]")
            }
            Self::Object(entries) => {
                f.write_str("{")?;
                for (i, (k, v)) in entries.iter().enumerate() {
                    if i > 0 {
                        f.write_str(",")?;
                    }
                    let key = serde_json::to_string(k).unwrap_or_default();
                    write!(f, "{key}:{v}")?;
                }
                f.write_str("}")
            }
        }
    }
}

impl<'de> Deserialize<'de> for OrderedJson {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct OrderedVisitor;

        impl<'de> Visitor<'de> for OrderedVisitor {
            type Value = OrderedJson;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("any valid JSON value")
            }

            fn visit_bool<E>(self, v: bool) -> Result<Self::Value, E> {
                Ok(OrderedJson::Bool(v))
            }

            fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E> {
                Ok(OrderedJson::Number(v.to_string()))
            }

            fn visit_i128<E>(self, v: i128) -> Result<Self::Value, E> {
                Ok(OrderedJson::Number(v.to_string()))
            }

            fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E> {
                Ok(OrderedJson::Number(v.to_string()))
            }

            fn visit_u128<E>(self, v: u128) -> Result<Self::Value, E> {
                Ok(OrderedJson::Number(v.to_string()))
            }

            fn visit_f64<E>(self, v: f64) -> Result<Self::Value, E> {
                Ok(OrderedJson::Number(v.to_string()))
            }

            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                Ok(OrderedJson::String(v.to_owned()))
            }

            fn visit_string<E>(self, v: String) -> Result<Self::Value, E> {
                Ok(OrderedJson::String(v))
            }

            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(OrderedJson::Null)
            }

            fn visit_none<E>(self) -> Result<Self::Value, E> {
                Ok(OrderedJson::Null)
            }

            fn visit_some<D: Deserializer<'de>>(
                self,
                deserializer: D,
            ) -> Result<Self::Value, D::Error> {
                Deserialize::deserialize(deserializer)
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let mut items = Vec::with_capacity(seq.size_hint().unwrap_or(0));
                while let Some(item) = seq.next_element()? {
                    items.push(item);
                }
                Ok(OrderedJson::Array(items))
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut entries = Vec::with_capacity(map.size_hint().unwrap_or(0));
                while let Some((k, v)) = map.next_entry()? {
                    entries.push((k, v));
                }
                Ok(OrderedJson::Object(entries))
            }
        }

        deserializer.deserialize_any(OrderedVisitor)
    }
}

/// Rows sent for one table; a bigger table is cut with a note.
pub const MAX_ROWS: usize = 20_000;
pub const MAX_COLS: usize = 512;
/// Values read of one record: some may fall outside the first [`MAX_COLS`] columns.
pub const MAX_FIELDS: usize = MAX_COLS * 2;
pub const MAX_FLATTEN_DEPTH: usize = 32;

/// One grid read from a file: CSV / TSV, a JSON list, or a ScriptableObject list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Table {
    /// "rows" for a CSV, the field name for a JSON or ScriptableObject list.
    pub name: String,
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

/// One table compared across two versions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct TableDiff {
    pub name: String,
    /// Columns of both versions, the newer one's order first.
    pub columns: Vec<String>,
    pub added_columns: Vec<String>,
    pub removed_columns: Vec<String>,
    /// The column rows were matched by, or `None` when they were matched by position
    /// (no usable key: its values repeat).
    pub key: Option<String>,
    pub rows: Vec<RowDiff>,
    pub row_count: usize,
    pub changed: usize,
    pub changed_cells: usize,
    pub added: usize,
    pub removed: usize,
    /// The table had more than [`MAX_ROWS`] rows; only the first were compared.
    pub truncated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum RowState {
    Same,
    Changed,
    Added,
    Removed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
pub struct RowDiff {
    pub state: RowState,
    /// One per column: `[old, new]`, `None` where that version has no such cell.
    pub cells: Vec<[Option<String>; 2]>,
}

/// Reads the tables in a CSV, TSV or JSON file.
///
/// # Errors
/// A plain-words reason when the file can't be read as one.
pub fn read_tables(bytes: &[u8], path: &str) -> Result<Vec<Table>, String> {
    let text = decode_text(bytes);
    let ext = path
        .rsplit_once('.')
        .map_or("", |(_, e)| e)
        .to_ascii_lowercase();
    match ext.as_str() {
        "json" => json_tables(&text),
        "tsv" => csv_table(&text, b'\t'),
        _ => csv_table(&text, sniff_delimiter(&text)),
    }
}

/// UTF-8 (BOM or not) or UTF-16 with a BOM, as Excel exports it.
fn decode_text(bytes: &[u8]) -> String {
    let utf16 = |le: bool| {
        let units: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| {
                if le {
                    u16::from_le_bytes(c)
                } else {
                    u16::from_be_bytes(c)
                }
            })
            .collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xFF, 0xFE, ..] => utf16(true),
        [0xFE, 0xFF, ..] => utf16(false),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

/// `,`, `;` or tab: whichever splits the header line most often outside quotes.
fn sniff_delimiter(text: &str) -> u8 {
    let first = text.lines().next().unwrap_or("");
    let count = |d: char| {
        let mut quoted = false;
        first
            .chars()
            .filter(|&c| {
                if c == '"' {
                    quoted = !quoted;
                }
                c == d && !quoted
            })
            .count()
    };
    let mut best = (b',', count(','));
    for (ch, delim) in [(';', b';'), ('\t', b'\t')] {
        let n = count(ch);
        if n > best.1 {
            best = (delim, n);
        }
    }
    best.0
}

fn csv_table(text: &str, delimiter: u8) -> Result<Vec<Table>, String> {
    let mut reader = csv::ReaderBuilder::new()
        .delimiter(delimiter)
        .flexible(true)
        .has_headers(true)
        .from_reader(text.as_bytes());
    let columns: Vec<String> = reader
        .headers()
        .map_err(|e| format!("not a table this viewer can read ({e})"))?
        .iter()
        .take(MAX_COLS)
        .map(str::to_owned)
        .collect();
    let mut rows = Vec::new();
    for record in reader.records() {
        if rows.len() > MAX_ROWS {
            break;
        }
        let record = record.map_err(|e| format!("not a table this viewer can read ({e})"))?;
        rows.push(record.iter().take(MAX_COLS).map(str::to_owned).collect());
    }
    Ok(vec![Table {
        name: "rows".into(),
        columns,
        rows,
    }])
}

/// A top-level list becomes one table; a top-level object gives one table per
/// list of records it holds, and a "fields" table of everything else.
fn json_tables(text: &str) -> Result<Vec<Table>, String> {
    let value: OrderedJson =
        serde_json::from_str(text).map_err(|e| format!("not JSON this viewer can read ({e})"))?;
    let mut tables = Vec::new();
    match &value {
        OrderedJson::Array(items) => tables.push(records("rows", items.iter().map(Record::Json))),
        OrderedJson::Object(map) => {
            let mut fields = Vec::new();
            for (k, v) in map {
                match v {
                    OrderedJson::Array(items)
                        if !items.is_empty() && items.iter().all(OrderedJson::is_object) =>
                    {
                        tables.push(records(k, items.iter().map(Record::Json)));
                    }
                    _ => flatten_json(k, v, 0, MAX_ROWS + 1, &mut fields),
                }
            }
            if !fields.is_empty() {
                tables.insert(0, key_values(fields));
            }
        }
        other => {
            let mut fields = Vec::new();
            flatten_json("value", other, 0, MAX_ROWS + 1, &mut fields);
            tables.push(key_values(fields));
        }
    }
    Ok(tables)
}

/// A record of a list: its fields flattened to `a.b` / `a[2].c` paths.
pub enum Record<'a> {
    Json(&'a OrderedJson),
    Flat(Vec<(String, String)>),
}

/// A table with the union of the records' columns, in first-seen order.
pub fn records<'a>(name: &str, items: impl Iterator<Item = Record<'a>>) -> Table {
    let mut columns: Vec<String> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    let mut flat_rows = Vec::new();
    for item in items {
        if flat_rows.len() > MAX_ROWS {
            break;
        }
        let fields = match item {
            Record::Json(OrderedJson::Object(map)) => {
                let mut f = Vec::new();
                for (k, v) in map {
                    flatten_json(k, v, 0, MAX_FIELDS, &mut f);
                    if f.len() >= MAX_FIELDS {
                        break;
                    }
                }
                f
            }
            Record::Json(v) => {
                let mut f = Vec::new();
                flatten_json("value", v, 0, MAX_FIELDS, &mut f);
                f
            }
            Record::Flat(f) => f,
        };
        let mut admitted = Vec::with_capacity(fields.len().min(MAX_COLS));
        for (k, v) in fields {
            if let Some(&col) = index.get(&k) {
                admitted.push((col, v));
            } else if columns.len() < MAX_COLS {
                let col = columns.len();
                index.insert(k.clone(), col);
                columns.push(k);
                admitted.push((col, v));
            }
        }
        flat_rows.push(admitted);
    }
    let rows = flat_rows
        .into_iter()
        .map(|fields| {
            let mut row = vec![String::new(); columns.len()];
            for (col, v) in fields {
                row[col] = v;
            }
            row
        })
        .collect();
    Table {
        name: name.to_owned(),
        columns,
        rows,
    }
}

pub fn key_values(fields: Vec<(String, String)>) -> Table {
    Table {
        name: "fields".into(),
        columns: vec!["field".into(), "value".into()],
        rows: fields
            .into_iter()
            .take(MAX_ROWS + 1)
            .map(|(k, v)| vec![k, v])
            .collect(),
    }
}

/// Adds `v`'s values to `out`, up to `max` in all.
fn flatten_json(
    prefix: &str,
    v: &OrderedJson,
    depth: usize,
    max: usize,
    out: &mut Vec<(String, String)>,
) {
    if out.len() >= max {
        return;
    }
    if depth >= MAX_FLATTEN_DEPTH {
        out.push((prefix.to_owned(), v.to_string()));
        return;
    }
    match v {
        OrderedJson::Object(map) if !map.is_empty() => {
            for (k, v) in map {
                if out.len() >= max {
                    break;
                }
                flatten_json(&format!("{prefix}.{k}"), v, depth + 1, max, out);
            }
        }
        OrderedJson::Array(items) if !items.is_empty() => {
            for (i, v) in items.iter().enumerate() {
                if out.len() >= max {
                    break;
                }
                flatten_json(&format!("{prefix}[{i}]"), v, depth + 1, max, out);
            }
        }
        OrderedJson::String(s) => out.push((prefix.to_owned(), s.clone())),
        OrderedJson::Null => out.push((prefix.to_owned(), "null".into())),
        other => out.push((prefix.to_owned(), other.to_string())),
    }
}

/// The column rows are matched by: `id`, else `key`, else `name`, else the first;
/// `None` when its values repeat in either version.
fn key_column(columns: &[String], sides: &[&Table]) -> Option<usize> {
    let pick = ["id", "key", "name", "field"]
        .iter()
        .find_map(|want| columns.iter().position(|c| c.eq_ignore_ascii_case(want)))
        .or((!columns.is_empty()).then_some(0))?;
    let name = &columns[pick];
    for t in sides {
        let at = t.columns.iter().position(|c| c == name)?;
        let mut seen = BTreeSet::new();
        if !t
            .rows
            .iter()
            .all(|r| seen.insert(r.get(at).map_or("", String::as_str)))
        {
            return None;
        }
    }
    Some(pick)
}

/// Compares the tables of two versions by name; a lone version compares as all "same".
#[must_use]
pub fn diff_tables(before: Option<&[Table]>, after: &[Table]) -> Vec<TableDiff> {
    let empty = Table {
        name: String::new(),
        columns: Vec::new(),
        rows: Vec::new(),
    };
    let mut out: Vec<TableDiff> = after
        .iter()
        .map(|a| {
            let b = before.map(|b| b.iter().find(|t| t.name == a.name).unwrap_or(&empty));
            diff_table(b, a)
        })
        .collect();
    for b in before.unwrap_or_default() {
        if !after.iter().any(|a| a.name == b.name) {
            let mut d = diff_table(
                Some(b),
                &Table {
                    name: b.name.clone(),
                    ..empty.clone()
                },
            );
            d.name = b.name.clone();
            out.push(d);
        }
    }
    out
}

fn diff_table(before: Option<&Table>, after: &Table) -> TableDiff {
    let truncated = after.rows.len() > MAX_ROWS || before.is_some_and(|b| b.rows.len() > MAX_ROWS);
    fn cut(t: &Table) -> std::borrow::Cow<'_, Table> {
        if t.rows.len() <= MAX_ROWS {
            return std::borrow::Cow::Borrowed(t);
        }
        std::borrow::Cow::Owned(Table {
            name: t.name.clone(),
            columns: t.columns.clone(),
            rows: t.rows[..MAX_ROWS].to_vec(),
        })
    }
    let after = cut(after);
    let after = after.as_ref();
    let before = before.map(cut);
    let before = before.as_deref();
    let mut columns: Vec<String> = after.columns.clone();
    let mut removed_columns = Vec::new();
    let mut added_columns = Vec::new();
    if let Some(b) = &before {
        let mut counts_after: HashMap<&str, usize> = HashMap::new();
        for c in &after.columns {
            *counts_after.entry(c.as_str()).or_default() += 1;
        }
        let mut counts_before: HashMap<&str, usize> = HashMap::new();
        for c in &b.columns {
            let occ = counts_before.entry(c.as_str()).or_default();
            *occ += 1;
            if *occ > counts_after.get(c.as_str()).copied().unwrap_or(0) {
                columns.push(c.clone());
                removed_columns.push(c.clone());
            }
        }
        if !b.columns.is_empty() {
            let mut before_total: HashMap<&str, usize> = HashMap::new();
            for c in &b.columns {
                *before_total.entry(c.as_str()).or_default() += 1;
            }
            let mut seen_after: HashMap<&str, usize> = HashMap::new();
            for c in &after.columns {
                let occ = seen_after.entry(c.as_str()).or_default();
                *occ += 1;
                if *occ > before_total.get(c.as_str()).copied().unwrap_or(0) {
                    added_columns.push(c.clone());
                }
            }
        }
    }
    let keyed = |cols: &[String]| -> Vec<(String, usize)> {
        let mut seen: HashMap<&str, usize> = HashMap::new();
        cols.iter()
            .map(|c| {
                let occ = seen.entry(c.as_str()).or_default();
                let out = (c.clone(), *occ);
                *occ += 1;
                out
            })
            .collect()
    };
    let column_keys = keyed(&columns);
    // Where each (column, occurrence) is in a table, worked out once per table.
    let places = |t: &Table| -> Vec<Option<usize>> {
        let mut seen: HashMap<&str, usize> = HashMap::new();
        let at: HashMap<(&str, usize), usize> = t
            .columns
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let occ = seen.entry(c.as_str()).or_default();
                let key = (c.as_str(), *occ);
                *occ += 1;
                (key, i)
            })
            .collect();
        column_keys
            .iter()
            .map(|(c, occ)| at.get(&(c.as_str(), *occ)).copied())
            .collect()
    };
    let cell = |places: &[Option<usize>], row: &[String], col: usize| {
        places[col].map(|i| row.get(i).cloned().unwrap_or_default())
    };
    let row_cells = |places: &[Option<usize>], row: &[String]| -> Vec<Option<String>> {
        (0..columns.len()).map(|c| cell(places, row, c)).collect()
    };
    let in_after = places(after);
    let Some(b) = before else {
        let rows = after
            .rows
            .iter()
            .map(|r| RowDiff {
                state: RowState::Same,
                cells: row_cells(&in_after, r)
                    .into_iter()
                    .map(|n| [None, n])
                    .collect(),
            })
            .collect();
        return TableDiff {
            name: after.name.clone(),
            row_count: after.rows.len(),
            columns,
            added_columns,
            removed_columns,
            key: None,
            rows,
            changed: 0,
            changed_cells: 0,
            added: 0,
            removed: 0,
            truncated,
        };
    };
    let key = key_column(&columns, &[b, after]);
    let in_b = places(b);
    let key_of = |places: &[Option<usize>], r: &[String]| key.and_then(|k| cell(places, r, k));
    let mut b_index: HashMap<String, usize> = HashMap::new();
    if key.is_some() {
        for (i, r) in b.rows.iter().enumerate() {
            b_index.insert(key_of(&in_b, r).unwrap_or_default(), i);
        }
    }
    let mut used = vec![false; b.rows.len()];
    let mut rows = Vec::new();
    let (mut changed, mut changed_cells, mut added) = (0, 0, 0);
    for (i, r) in after.rows.iter().enumerate() {
        let matched = if key.is_some() {
            b_index
                .get(&key_of(&in_after, r).unwrap_or_default())
                .copied()
        } else {
            (i < b.rows.len()).then_some(i)
        };
        let Some(bi) = matched else {
            added += 1;
            rows.push(RowDiff {
                state: RowState::Added,
                cells: row_cells(&in_after, r)
                    .into_iter()
                    .map(|n| [None, n])
                    .collect(),
            });
            continue;
        };
        used[bi] = true;
        let cells: Vec<[Option<String>; 2]> = (0..columns.len())
            .map(|c| [cell(&in_b, &b.rows[bi], c), cell(&in_after, r, c)])
            .collect();
        let diffs = cells
            .iter()
            .filter(|[o, n]| o.is_some() && n.is_some() && o != n)
            .count();
        if diffs > 0 {
            changed += 1;
            changed_cells += diffs;
        }
        rows.push(RowDiff {
            state: if diffs > 0 {
                RowState::Changed
            } else {
                RowState::Same
            },
            cells,
        });
    }
    let mut removed = 0;
    for (bi, r) in b.rows.iter().enumerate() {
        if !used[bi] {
            removed += 1;
            rows.push(RowDiff {
                state: RowState::Removed,
                cells: row_cells(&in_b, r).into_iter().map(|o| [o, None]).collect(),
            });
        }
    }
    TableDiff {
        name: after.name.clone(),
        row_count: after.rows.len(),
        key: key.map(|k| columns[k].clone()),
        columns,
        added_columns,
        removed_columns,
        rows,
        changed,
        changed_cells,
        added,
        removed,
        truncated,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn csv(text: &str) -> Vec<Table> {
        read_tables(text.as_bytes(), "a.csv").unwrap()
    }

    #[test]
    fn columns_with_the_same_name_are_compared_each_with_its_own() {
        let before = csv("id,name,name\n1,Skiff,Fast\n");
        let changed = &diff_tables(Some(&before), &csv("id,name,name\n1,Skiff,Slow\n"))[0];
        assert_eq!(changed.changed_cells, 1);
        assert_eq!(
            changed.rows[0].cells[1..],
            [
                [Some("Skiff".into()), Some("Skiff".into())],
                [Some("Fast".into()), Some("Slow".into())]
            ]
        );
        let one = csv("id,name\n1,Skiff\n");
        let added = &diff_tables(Some(&one), &before)[0];
        assert_eq!(
            (added.added_columns.as_slice(), added.changed),
            (&["name".to_owned()][..], 0)
        );
        let removed = &diff_tables(Some(&before), &one)[0];
        assert_eq!(
            (removed.removed_columns.as_slice(), removed.changed),
            (&["name".to_owned()][..], 0)
        );
    }

    #[test]
    fn matches_rows_by_id_so_a_reorder_is_no_change() {
        let before = csv("id,name,speed\nskiff,Skiff,12\ntug,Tug,7\nraft,Raft,4\n");
        let after = csv("id,name,speed\ntug,Tug,7\nskiff,Skiff,13.5\nfoil,Hydrofoil,22\n");
        let d = &diff_tables(Some(&before), &after)[0];
        assert_eq!(d.key.as_deref(), Some("id"));
        let states: Vec<_> = d.rows.iter().map(|r| r.state).collect();
        assert_eq!(
            states,
            [
                RowState::Same,
                RowState::Changed,
                RowState::Added,
                RowState::Removed
            ]
        );
        assert_eq!(d.rows[1].cells[2], [Some("12".into()), Some("13.5".into())]);
        assert_eq!(
            (d.changed, d.changed_cells, d.added, d.removed),
            (1, 1, 1, 1)
        );
    }

    #[test]
    fn falls_back_to_position_when_the_key_repeats_and_tracks_columns() {
        let before = csv("kind,speed\nboat,1\nboat,2\n");
        let after = csv("kind,speed,cost\nboat,1,5\nboat,3,6\n");
        let d = &diff_tables(Some(&before), &after)[0];
        assert_eq!(d.key, None);
        assert_eq!(d.added_columns, ["cost"]);
        assert_eq!(d.rows[1].cells[1], [Some("2".into()), Some("3".into())]);
        assert_eq!(d.rows[1].cells[2], [None, Some("6".into())]);
        assert_eq!(d.changed_cells, 1);
    }

    #[test]
    fn reads_messy_csv_semicolons_quotes_and_utf16() {
        let t = &csv("id;note\n1;\"a; b\"\n2;\"two\nlines\"\n")[0];
        assert_eq!(t.columns, ["id", "note"]);
        assert_eq!(t.rows[1], ["2", "two\nlines"]);
        let mut utf16 = vec![0xFF, 0xFE];
        for u in "id\tx\n1\tä\n".encode_utf16() {
            utf16.extend_from_slice(&u.to_le_bytes());
        }
        let t = &read_tables(&utf16, "a.tsv").unwrap()[0];
        assert_eq!(t.rows[0], ["1", "ä"]);
        assert_eq!(
            read_tables(b"\xEF\xBB\xBFa,b\n1,2\n", "x.csv").unwrap()[0].columns,
            ["a", "b"]
        );
    }

    #[test]
    fn reads_json_lists_and_flattens_nested_fields() {
        let t = read_tables(
            br#"{"version": 2, "boats": [{"id": "skiff", "stats": {"speed": 12}, "tags": ["a"]}, {"id": "tug", "cost": null}]}"#,
            "b.json",
        )
        .unwrap();
        assert_eq!(t[0].name, "fields");
        assert_eq!(t[0].rows, [["version", "2"]]);
        assert_eq!(t[1].name, "boats");
        assert_eq!(t[1].columns, ["id", "stats.speed", "tags[0]", "cost"]);
        assert_eq!(t[1].rows[1], ["tug", "", "", "null"]);
        let ordered = read_tables(br#"[{"zeta": 1, "alpha": 2}]"#, "o.json").unwrap();
        assert_eq!(
            ordered[0].columns,
            ["zeta", "alpha"],
            "file order, not sorted"
        );
        assert!(read_tables(b"{", "b.json").is_err());
        let top = read_tables(br#"[{"a":1},{"a":2,"b":true}]"#, "c.json").unwrap();
        assert_eq!(top[0].rows, [["1", ""], ["2", "true"]]);
    }

    #[test]
    fn a_lone_version_and_a_dropped_table() {
        let after = csv("id,x\n1,2\n");
        let d = &diff_tables(None, &after)[0];
        assert_eq!(d.rows[0].state, RowState::Same);
        assert_eq!(d.rows[0].cells[1], [None, Some("2".into())]);
        let before = read_tables(br#"{"a":[{"id":1}],"b":[{"id":2}]}"#, "x.json").unwrap();
        let after = read_tables(br#"{"a":[{"id":1}]}"#, "x.json").unwrap();
        let d = diff_tables(Some(&before), &after);
        assert_eq!(d.len(), 2);
        assert_eq!((d[1].name.as_str(), d[1].removed), ("b", 1));
    }

    #[test]
    fn a_long_json_list_of_values_is_read_whole() {
        let costs: Vec<String> = (0..3000).map(|i| i.to_string()).collect();
        let json = format!(r#"{{"costs":[{}]}}"#, costs.join(","));
        let tables = read_tables(json.as_bytes(), "costs.json").unwrap();
        assert_eq!(tables[0].rows.len(), 3000);
    }

    #[test]
    fn prefers_comma_on_delimiter_tie_and_bounds_sparse_json_columns() {
        assert_eq!(sniff_delimiter("a,b;c\t1\n1,2;3\t4\n"), b',');
        let objs: Vec<String> = (0..(MAX_COLS + 50))
            .map(|i| format!(r#"{{"c{i}": {i}}}"#))
            .collect();
        let json = format!("[{}]", objs.join(","));
        let tables = read_tables(json.as_bytes(), "sparse.json").unwrap();
        assert_eq!(tables[0].columns.len(), MAX_COLS);
        assert_eq!(tables[0].rows.len(), MAX_COLS + 50);
    }
}
