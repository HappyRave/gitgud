use std::cmp::Ordering;

use gix::bstr::BStr;
use gix::index::entry::Flags;
use gix::index::{Entry, State};

/// The paths whose entries differ between `then` and `now`, sorted, each once. Both indexes are
/// sorted by path and stage, so one walk over the two tells.
pub(crate) fn moved_paths<'a>(
    then: &'a State,
    now: &'a State,
    same: impl Fn(&Entry, &Entry) -> bool,
) -> Vec<&'a BStr> {
    let (a, b) = (then.entries(), now.entries());
    let (mut i, mut j) = (0, 0);
    let mut moved: Vec<&BStr> = Vec::new();
    while i < a.len() || j < b.len() {
        let order = match (a.get(i), b.get(j)) {
            (Some(x), Some(y)) => x
                .path(then)
                .cmp(y.path(now))
                .then(x.stage_raw().cmp(&y.stage_raw())),
            (Some(_), None) => Ordering::Less,
            (None, _) => Ordering::Greater,
        };
        let path = match order {
            Ordering::Less => a[i].path(then),
            _ => b[j].path(now),
        };
        if (order != Ordering::Equal || !same(&a[i], &b[j])) && moved.last() != Some(&path) {
            moved.push(path);
        }
        i += usize::from(order != Ordering::Greater);
        j += usize::from(order != Ordering::Less);
    }
    moved
}

/// Whether both entries stage the same thing, whatever their stat data.
pub(crate) fn same_content(a: &Entry, b: &Entry) -> bool {
    a.id == b.id && a.mode == b.mode
}

/// The paths a status has to look at again once `then` became `now`.
pub(crate) fn restaged_paths<'a>(then: &'a State, now: &'a State) -> Vec<&'a BStr> {
    let flags = Flags::ASSUME_VALID | Flags::INTENT_TO_ADD | Flags::SKIP_WORKTREE;
    moved_paths(then, now, |a, b| {
        same_content(a, b) && a.flags & flags == b.flags & flags
    })
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeSet, HashSet};

    use gix::index::entry::{Mode, Stat};
    use proptest::prelude::*;

    use super::*;

    type Staged = (u8, u32, u8);

    fn index(entries: &BTreeSet<(u8, u32)>, ids: &[u8]) -> (State, HashSet<Staged>) {
        let mut state = State::new(gix::hash::Kind::Sha1);
        let mut staged = HashSet::new();
        for (n, &(path, stage)) in entries.iter().enumerate() {
            let id = ids.get(n).copied().unwrap_or(0) % 3;
            staged.insert((path, stage, id));
            state.dangerously_push_entry(
                Stat::default(),
                gix::ObjectId::from_bytes_or_panic(&[id; 20]),
                Flags::from_bits_retain(stage << 12),
                Mode::FILE,
                format!("f{path}").as_str().into(),
            );
        }
        state.sort_entries();
        (state, staged)
    }

    proptest! {
        #[test]
        fn one_walk_finds_what_comparing_the_sets_does(
            then in prop::collection::btree_set((0u8..12, 0u32..4), 0..16),
            now in prop::collection::btree_set((0u8..12, 0u32..4), 0..16),
            ids in prop::collection::vec(any::<u8>(), 16),
            other_ids in prop::collection::vec(any::<u8>(), 16),
        ) {
            let (then, a) = index(&then, &ids);
            let (now, b) = index(&now, &other_ids);
            let expected: BTreeSet<String> =
                a.symmetric_difference(&b).map(|(path, ..)| format!("f{path}")).collect();
            let found: Vec<String> =
                restaged_paths(&then, &now).iter().map(ToString::to_string).collect();
            prop_assert_eq!(found, expected.into_iter().collect::<Vec<_>>());
        }
    }
}
