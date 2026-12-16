use std::collections::HashMap;
use std::sync::Arc;

use gix::ObjectId;
use rayon::prelude::*;

use crate::diff::file_change;
use crate::repo::{Error, Repo, read_err, shallow_commits};

const MAX_CHANGED_PATHS: usize = 10_000;
const EVICT_TO_CHANGED_PATHS: usize = MAX_CHANGED_PATHS * 3 / 4;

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

    pub fn insert_batch(&mut self, items: Vec<(ObjectId, Arc<str>)>) {
        for (id, paths) in items {
            self.tick += 1;
            self.map.insert(id, (self.tick, paths));
        }
        if self.map.len() > MAX_CHANGED_PATHS {
            let mut order: Vec<(u64, ObjectId)> = self
                .map
                .iter()
                .map(|(&id, &(tick, _))| (tick, id))
                .collect();
            order.sort_unstable_by_key(|&(tick, _)| tick);
            let remove_count = self.map.len().saturating_sub(EVICT_TO_CHANGED_PATHS);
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
    /// not seen yet are diffed in parallel.
    ///
    /// # Errors
    /// [`Error::Read`] when a commit or tree can't be read.
    pub(crate) fn changed_paths(&self, ids: &[ObjectId]) -> Result<Vec<Arc<str>>, Error> {
        let mut out: Vec<Option<Arc<str>>> = vec![None; ids.len()];
        let mut missing_pos: Vec<(usize, ObjectId)> = Vec::new();
        let shallow = shallow_commits(&self.gix())?;
        {
            let mut cache = self
                .changed_paths
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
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
            let computed = unique_missing
                .par_iter()
                .map_init(
                    || self.gix(),
                    |repo, id| Ok((*id, paths_of(repo, *id, &shallow)?)),
                )
                .collect::<Result<Vec<_>, Error>>()?;
            let lookup: HashMap<ObjectId, Arc<str>> = computed.iter().cloned().collect();
            {
                let mut cache = self
                    .changed_paths
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                cache.insert_batch(computed);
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
