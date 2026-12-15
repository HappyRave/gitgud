use std::cmp::Ordering;
use std::collections::HashMap;

use crate::tags::TagInfo;

/// Sorts tags as versions, newest first (`1.10` before `1.2`, `1.2` before
/// `1.2-rc1`). Each kind of tag (`v`, `build-`, a plain name) stays together,
/// the kind tagged last on top.
pub(crate) fn sort_tags(tags: &mut [TagInfo]) {
    let mut newest: HashMap<String, i64> = HashMap::new();
    for tag in tags.iter() {
        let time = newest.entry(kind(&tag.name)).or_insert(tag.time);
        *time = (*time).max(tag.time);
    }
    tags.sort_by_cached_key(|tag| {
        let kind = kind(&tag.name);
        Key {
            newest: newest[&kind],
            kind,
            version: version(&tag.name).to_owned(),
        }
    });
}

#[derive(PartialEq, Eq)]
struct Key {
    newest: i64,
    kind: String,
    version: String,
}

impl Ord for Key {
    fn cmp(&self, other: &Self) -> Ordering {
        (other.newest.cmp(&self.newest))
            .then_with(|| self.kind.cmp(&other.kind))
            .then_with(|| compare_versions(&other.version, &self.version))
    }
}

impl PartialOrd for Key {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn version(name: &str) -> &str {
    &name[name
        .find(|c: char| c.is_ascii_digit())
        .unwrap_or(name.len())..]
}

/// What comes before the version, `v1.2` and `1.2` being the same kind.
fn kind(name: &str) -> String {
    let prefix = name[..name.len() - version(name).len()].to_lowercase();
    match prefix.strip_suffix('v') {
        Some(rest) if !rest.ends_with(char::is_alphanumeric) => rest.to_owned(),
        _ => prefix,
    }
}

/// Runs of digits and of anything else, in turn.
fn runs(text: &str) -> impl Iterator<Item = &str> {
    text.as_bytes()
        .chunk_by(|a, b| a.is_ascii_digit() == b.is_ascii_digit())
        .scan(0, |at, run| {
            let start = *at;
            *at += run.len();
            Some(&text[start..*at])
        })
}

fn compare_versions(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (runs(a), runs(b));
    loop {
        let order = match (a.next(), b.next()) {
            (None, None) => return Ordering::Equal,
            (Some(rest), None) => past_the_end(rest),
            (None, Some(rest)) => past_the_end(rest).reverse(),
            (Some(x), Some(y)) => {
                let number = |s: &str| s.starts_with(|c: char| c.is_ascii_digit());
                if number(x) && number(y) {
                    let (x, y) = (x.trim_start_matches('0'), y.trim_start_matches('0'));
                    x.len().cmp(&y.len()).then_with(|| x.cmp(y))
                } else {
                    let rank = |s: &str| match s.as_bytes()[0] {
                        b'-' => 0,
                        b'.' => 2,
                        _ => 1,
                    };
                    rank(x).cmp(&rank(y)).then_with(|| x.cmp(y))
                }
            }
        };
        if order.is_ne() {
            return order;
        }
    }
}

/// A version that goes on where the other stops: `-rc1` comes before the release, `.1` after it.
fn past_the_end(rest: &str) -> Ordering {
    if rest.starts_with('-') {
        Ordering::Less
    } else {
        Ordering::Greater
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sorted(tags: &[(&str, i64)]) -> Vec<String> {
        let mut list: Vec<TagInfo> = tags
            .iter()
            .map(|&(name, time)| TagInfo {
                name: name.to_owned(),
                target: String::new(),
                short_target: String::new(),
                annotated: false,
                message: None,
                time,
            })
            .collect();
        sort_tags(&mut list);
        list.into_iter().map(|t| t.name).collect()
    }

    #[test]
    fn versions_sort_by_number_newest_first() {
        let names = [
            "1.1", "1.10", "1.2", "v1.11", "1.2.1", "1.2-rc1", "1.2-rc10", "1.2-rc2", "2.0",
        ];
        assert_eq!(
            sorted(&names.map(|n| (n, 0))),
            [
                "2.0", "v1.11", "1.10", "1.2.1", "1.2", "1.2-rc10", "1.2-rc2", "1.2-rc1", "1.1"
            ]
        );
    }

    #[test]
    fn each_kind_stays_together_the_latest_tagged_on_top() {
        assert_eq!(
            sorted(&[
                ("build-9", 10),
                ("v1.0", 5),
                ("before-the-rewrite", 7),
                ("build-10", 11),
                ("v0.9", 1),
                ("équipe-2", 0),
                ("équipe-12", 0),
            ]),
            [
                "build-10",
                "build-9",
                "before-the-rewrite",
                "v1.0",
                "v0.9",
                "équipe-12",
                "équipe-2"
            ]
        );
    }
}
