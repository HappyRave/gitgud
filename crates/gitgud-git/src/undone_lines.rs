use std::ops::Range;

use gix::diff::blob::{Algorithm, Hunk, InternedInput, diff_with_slider_heuristics};

/// Normalized `head`/`staged` pair and their diff hunks, reused across candidate commits.
pub(crate) struct PreparedStaged {
    head: Vec<u8>,
    staged: Vec<u8>,
    now: Vec<Hunk>,
}

impl PreparedStaged {
    pub(crate) fn new(head: &[u8], staged: &[u8]) -> Self {
        let head = without_cr(head);
        let staged = without_cr(staged);
        let now = hunks(&head, &staged);
        Self { head, staged, now }
    }

    pub(crate) fn takes_back_from(&self, before: &[u8], after: &[u8]) -> bool {
        let before = without_cr(before);
        let after = without_cr(after);
        let since = hunks(&after, &self.head);
        let (old, new) = (lines(&before), lines(&self.staged));
        let mut dropped = false;
        let mut kept = false;
        for change in hunks(&before, &after) {
            let removed = &old[range(&change.before)];
            let Some(place) = follow(&change.after, &since) else {
                kept = true;
                continue;
            };
            let undo = self
                .now
                .iter()
                .find(|h| h.before.start <= place.start && place.end <= h.before.end);
            if removed.iter().any(|line| !line.trim_ascii().is_empty()) {
                if undo.is_some_and(|h| contains(&new[range(&h.after)], removed)) {
                    return true;
                }
                kept = true;
            } else if undo.is_some_and(|h| h.after.len() + place.len() <= h.before.len()) {
                dropped = true;
            } else {
                kept = true;
            }
        }
        dropped && !kept
    }
}

/// Whether going from `head` to `staged` takes back what a commit did to a file, `before` to
/// `after`: it brings back lines the commit replaced, where they were, or drops all it added.
/// Line endings don't count.
#[cfg(test)]
pub(crate) fn takes_back(before: &[u8], after: &[u8], head: &[u8], staged: &[u8]) -> bool {
    PreparedStaged::new(head, staged).takes_back_from(before, after)
}

/// Where the lines `at` are once `changes` are made, `None` when one touches them.
fn follow(at: &Range<u32>, changes: &[Hunk]) -> Option<Range<u32>> {
    let mut start = at.start;
    for change in changes {
        if change.before.end <= at.start {
            start = start + (change.after.end - change.after.start)
                - (change.before.end - change.before.start);
        } else if change.before.start < at.end {
            return None;
        }
    }
    Some(start..start + (at.end - at.start))
}

fn range(r: &Range<u32>) -> Range<usize> {
    r.start as usize..r.end as usize
}

fn contains(lines: &[&[u8]], block: &[&[u8]]) -> bool {
    lines.windows(block.len()).any(|w| w == block)
}

fn hunks(old: &[u8], new: &[u8]) -> Vec<Hunk> {
    let input = InternedInput::new(old, new);
    diff_with_slider_heuristics(Algorithm::Histogram, &input)
        .hunks()
        .collect()
}

fn lines(text: &[u8]) -> Vec<&[u8]> {
    text.split_inclusive(|b| *b == b'\n').collect()
}

fn without_cr(text: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() + 1);
    for line in lines(text) {
        let line = line.strip_suffix(b"\n").unwrap_or(line);
        out.extend_from_slice(line.strip_suffix(b"\r").unwrap_or(line));
        out.push(b'\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn undone(before: &str, after: &str, head: &str, staged: &str) -> bool {
        takes_back(
            before.as_bytes(),
            after.as_bytes(),
            head.as_bytes(),
            staged.as_bytes(),
        )
    }

    #[test]
    fn a_replaced_line_back_in_its_place_is_taken_back() {
        let (before, after) = ("a\nx: 1\nb\nc\n", "a\nx: 2\nb\nc\n");
        assert!(undone(before, after, after, "a\nx: 1\nb\nmine\n"));
        assert!(undone(before, after, after, "a\r\nx: 1\r\nb\r\nc\r\n"));
        assert!(undone(
            before,
            after,
            "top\na\nx: 2\nb\nc\n",
            "top\na\nx: 1\nb\nc\n"
        ));
        assert!(!undone(before, after, after, "a\nx: 3\nb\nc\n"));
        assert!(!undone(before, after, after, "a\nx: 2\nb\nmine\n"));
        assert!(!undone(before, after, "a\nx: 4\nb\nc\n", "a\nx: 1\nb\nc\n"));
    }

    #[test]
    fn the_same_line_elsewhere_is_an_edit() {
        let before = "A\non: 0\nend\nB\non: 1\nend\n";
        let after = "A\non: 1\nend\nB\non: 1\nend\n";
        assert!(!undone(
            before,
            after,
            after,
            "A\non: 1\nend\nB\non: 0\nend\n"
        ));
        assert!(undone(before, after, after, before));
    }

    #[test]
    fn added_lines_are_taken_back_once_all_are_gone() {
        let (before, after) = ("a\nb\nc\n", "a\nnew\nb\nc\nlast\n");
        assert!(undone(before, after, after, "a\nb\nmine\nc\n"));
        assert!(!undone(before, after, after, "a\nb\nc\nlast\n"));
        assert!(!undone(before, after, after, "a\nnewer\nb\nc\nlaster\n"));
    }
}
