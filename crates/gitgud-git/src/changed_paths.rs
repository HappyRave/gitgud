use std::collections::HashMap;
use std::sync::Arc;

use gix::ObjectId;
use rayon::prelude::*;

use crate::diff::file_change;
use crate::repo::{Error, Repo, read_err, shallow_commits};
use crate::sync::lock;
use crate::task::Cancel;

const MAX_CHANGED_PATHS: usize = 10_000;
const MAX_KEEP_CHANGED_PATHS: usize = 50_000;
const EVICT_TO_CHANGED_PATHS: usize = MAX_CHANGED_PATHS * 3 / 4;
/// Commits diffed between two looks at the cancel flag.
const DIFF_CHUNK: usize = 2048;

#[derive(Clone, Default)]
pub(crate) struct ChangedPathsCache {
    map: HashMap<ObjectId, (u64, Arc<str>)>,
    tick: u64,
    shallow: Vec<ObjectId>,
}

impl ChangedPathsCache {
    /// Forgets everything once a shallow clone is cut elsewhere: the commits it was cut at
    /// have other changes now.
    pub fn cut_at(&mut self, shallow: &[ObjectId]) {
        if self.shallow != shallow {
            self.clear();
            self.shallow = shallow.to_vec();
        }
    }

    pub fn get(&mut self, id: &ObjectId) -> Option<Arc<str>> {
        let entry = self.map.get_mut(id)?;
        self.tick += 1;
        entry.0 = self.tick;
        Some(entry.1.clone())
    }

    /// Adds `items`, keeping at least the `keep` newest entries: a search over a long
    /// history keeps every commit it asked about, or the next one would diff them all again.
    pub fn insert_batch(&mut self, items: Vec<(ObjectId, Arc<str>)>, keep: usize) {
        let keep = keep.min(MAX_KEEP_CHANGED_PATHS);
        for (id, paths) in items {
            self.tick += 1;
            self.map.insert(id, (self.tick, paths));
        }
        if self.map.len() > MAX_CHANGED_PATHS.max(keep) {
            let mut order: Vec<(u64, ObjectId)> = self
                .map
                .iter()
                .map(|(&id, &(tick, _))| (tick, id))
                .collect();
            order.sort_unstable_by_key(|&(tick, _)| tick);
            let remove_count = self
                .map
                .len()
                .saturating_sub(EVICT_TO_CHANGED_PATHS.max(keep));
            for (_, id) in order.into_iter().take(remove_count) {
                self.map.remove(&id);
            }
        }
    }

    pub fn clear(&mut self) {
        self.map.clear();
        self.tick = 0;
    }
}

impl Repo {
    /// The paths each commit in `ids` changed against its first parent (an empty tree
    /// for a root commit), lowercased and joined by `\n`. Cached per commit; the ones
    /// not seen yet are diffed in parallel, a chunk at a time, so a cancelled search keeps
    /// what it read.
    ///
    /// # Errors
    /// [`Error::Read`] when a commit or tree can't be read, [`Error::Cancelled`].
    pub(crate) fn changed_paths(
        &self,
        ids: &[ObjectId],
        cancel: &Cancel,
    ) -> Result<Vec<Arc<str>>, Error> {
        let mut out: Vec<Option<Arc<str>>> = vec![None; ids.len()];
        let mut missing_pos: Vec<(usize, ObjectId)> = Vec::new();
        let shallow = shallow_commits(&self.gix())?;
        let cache_slot = self.caches.get_carry::<ChangedPathsCache>(false);
        {
            let mut cache = lock(&cache_slot);
            cache.cut_at(&shallow);
            let mut seen_missing = std::collections::HashSet::new();
            for (idx, &id) in ids.iter().enumerate() {
                if let Some(hit) = cache.get(&id) {
                    out[idx] = Some(hit);
                } else if seen_missing.insert(id) {
                    missing_pos.push((idx, id));
                }
            }
        }
        if !missing_pos.is_empty() {
            let unique_missing: Vec<ObjectId> = missing_pos.iter().map(|(_, id)| *id).collect();
            let mut lookup: HashMap<ObjectId, Arc<str>> =
                HashMap::with_capacity(unique_missing.len());
            for chunk in unique_missing.chunks(DIFF_CHUNK) {
                if cancel.is_cancelled() {
                    return Err(Error::Cancelled);
                }
                let computed = chunk
                    .par_iter()
                    .map_init(
                        || self.gix(),
                        |repo, id| Ok((*id, paths_of(repo, *id, &shallow)?)),
                    )
                    .collect::<Result<Vec<_>, Error>>()?;
                lookup.extend(computed.iter().cloned());
                lock(&cache_slot).insert_batch(computed, ids.len());
            }
            for (idx, &id) in ids.iter().enumerate() {
                if out[idx].is_none()
                    && let Some(paths) = lookup.get(&id)
                {
                    out[idx] = Some(paths.clone());
                }
            }
        }
        Ok(out.into_iter().flatten().collect())
    }
}

fn paths_of(repo: &gix::Repository, id: ObjectId, shallow: &[ObjectId]) -> Result<Arc<str>, Error> {
    let commit = repo.find_commit(id).map_err(read_err)?;
    let new_tree = commit.tree().map_err(read_err)?;
    let parent = commit.parent_ids().next();
    let old_tree = match parent.filter(|_| !shallow.contains(&id)) {
        Some(p) => repo
            .find_commit(p)
            .map_err(read_err)?
            .tree()
            .map_err(read_err)?,
        None => repo.empty_tree(),
    };
    let changes = repo
        .diff_tree_to_tree(
            &old_tree,
            &new_tree,
            gix::diff::Options::default().with_rewrites(None),
        )
        .map_err(read_err)?;
    let mut joined = String::new();
    for change in changes.iter().filter_map(file_change) {
        if !joined.is_empty() {
            joined.push('\n');
        }
        joined.push_str(&change.path.to_lowercase());
    }
    Ok(joined.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: u32) -> ObjectId {
        let mut bytes = [0u8; 20];
        bytes[..4].copy_from_slice(&n.to_be_bytes());
        ObjectId::from_bytes_or_panic(&bytes)
    }

    #[test]
    fn a_search_longer_than_the_cap_keeps_every_commit_it_asked_about() {
        let mut cache = ChangedPathsCache::default();
        cache.insert_batch(vec![(id(0), "old".into())], 1);
        let total = MAX_CHANGED_PATHS as u32 * 2;
        let all: Vec<_> = (1..=total).map(|n| (id(n), Arc::from("p"))).collect();
        for chunk in all.chunks(DIFF_CHUNK) {
            cache.insert_batch(chunk.to_vec(), total as usize);
        }

        assert!((1..=total).all(|n| cache.get(&id(n)).is_some()));
        assert!(
            cache.get(&id(0)).is_none(),
            "what the search didn't ask about goes"
        );

        cache.insert_batch(vec![(id(total + 1), "q".into())], 1);
        assert_eq!(
            cache.map.len(),
            EVICT_TO_CHANGED_PATHS,
            "a short search trims it back"
        );
    }
}
