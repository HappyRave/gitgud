use std::collections::{BTreeMap, BTreeSet};

/// Longest pattern list passed on one command line (Windows caps it near 32k).
const ARG_BUDGET: usize = 24_000;

/// Comma-joined pattern lists, each short enough for one command line.
pub(super) fn pattern_chunks(patterns: impl Iterator<Item = String>) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for p in patterns {
        if !cur.is_empty() && cur.len() + p.len() + 1 > ARG_BUDGET {
            out.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push(',');
        }
        cur.push_str(&p);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// `path` as a git-lfs include pattern matching it: characters git-lfs would read as
/// wildcards or list separators become `?` (any one character), so the pattern may
/// match a sibling that differs only there, never miss the file.
pub(super) fn pattern(path: &str) -> String {
    let n = path.chars().count();
    path.chars()
        .enumerate()
        .map(|(i, c)| match c {
            ',' | '*' | '?' | '[' | ']' | '\\' | '!' | '\r' | '\t' | '\n' => '?',
            '#' if i == 0 => '?',
            ' ' if i == 0 || i + 1 == n => '?',
            _ => c,
        })
        .collect()
}

/// The include patterns for `wanted`: a folder whose every LFS file is wanted becomes one
/// pattern (only below the top level, where a bare name would match at any depth).
pub(super) fn include_patterns(wanted: &BTreeSet<String>, all: &[String]) -> Vec<String> {
    let mut per_dir: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    for path in all {
        let w = wanted.contains(path);
        let mut at = path.len();
        while let Some(i) = path[..at].rfind('/') {
            let e = per_dir.entry(&path[..i]).or_default();
            e.0 += 1;
            e.1 += usize::from(w);
            at = i;
        }
    }
    let whole = |dir: &str| per_dir.get(dir).is_some_and(|(n, w)| n == w) && dir.contains('/');
    let mut out = Vec::new();
    let mut taken: Vec<&str> = Vec::new();
    for path in wanted {
        let mut top = None;
        let mut at = path.len();
        while let Some(i) = path[..at].rfind('/') {
            if whole(&path[..i]) {
                top = Some(&path[..i]);
            }
            at = i;
        }
        match top {
            Some(dir) if taken.last() == Some(&dir) => {}
            Some(dir) => {
                taken.push(dir);
                out.push(pattern(dir));
            }
            None => out.push(pattern(path)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_never_miss_a_path() {
        assert_eq!(pattern("Assets/a b/c.png"), "Assets/a b/c.png");
        assert_eq!(pattern("Assets/x,y [1]*.png"), "Assets/x?y ?1??.png");
        assert_eq!(pattern("#notes.png"), "?notes.png");
        assert_eq!(pattern("Assets/a#b.png"), "Assets/a#b.png");
        assert_eq!(pattern("trailing "), "trailing?");
    }

    #[test]
    fn whole_folders_become_one_pattern_below_the_top_level() {
        let all: Vec<String> = [
            "Assets/A/1.png",
            "Assets/A/2.png",
            "Assets/A/B/3.png",
            "Assets/C/4.png",
            "Assets/C/5.png",
            "top.png",
        ]
        .map(String::from)
        .to_vec();
        let wanted: BTreeSet<String> = [
            "Assets/A/1.png",
            "Assets/A/2.png",
            "Assets/A/B/3.png",
            "Assets/C/4.png",
            "top.png",
        ]
        .map(String::from)
        .into();
        assert_eq!(
            include_patterns(&wanted, &all),
            ["Assets/A", "Assets/C/4.png", "top.png"]
        );
    }
}
