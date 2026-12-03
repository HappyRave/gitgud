use std::sync::Arc;

use gix::ObjectId;
use rayon::prelude::*;

use crate::diff::file_change;
use crate::repo::{Error, Repo, read_err};

impl Repo {
    /// The paths each commit in `ids` changed against its first parent (an empty tree
    /// for a root commit), lowercased and joined by `\n`. Cached per commit; the ones
    /// not seen yet are diffed in parallel.
    ///
    /// # Errors
    /// [`Error::Read`] when a commit or tree can't be read.
    pub(crate) fn changed_paths(&self, ids: &[ObjectId]) -> Result<Vec<Arc<str>>, Error> {
        let missing: Vec<ObjectId> = {
            let cache = self
                .changed_paths
                .lock()
                .expect("changed paths lock poisoned");
            ids.iter()
                .filter(|id| !cache.contains_key(*id))
                .copied()
                .collect()
        };
        let computed = missing
            .par_iter()
            .map_init(|| self.gix(), |repo, id| Ok((*id, paths_of(repo, *id)?)))
            .collect::<Result<Vec<_>, Error>>()?;
        let mut cache = self
            .changed_paths
            .lock()
            .expect("changed paths lock poisoned");
        cache.extend(computed);
        Ok(ids.iter().map(|id| cache[id].clone()).collect())
    }
}

fn paths_of(repo: &gix::Repository, id: ObjectId) -> Result<Arc<str>, Error> {
    let commit = repo.find_commit(id).map_err(read_err)?;
    let new_tree = commit.tree().map_err(read_err)?;
    let old_tree = match commit.parent_ids().next() {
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
