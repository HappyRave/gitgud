use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use super::ModelInfo;

/// How many `model_info` results a repo keeps: a big scene's models, both sides.
const KEPT_INFOS: usize = 2048;

/// Where a version's files come from: a commit's tree never changes, the rest can.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum Origin {
    Tree(gix::ObjectId),
    Live(&'static str),
}

/// Recent `model_info` results, least recently used first.
#[derive(Default)]
pub(crate) struct InfoCache {
    entries: HashMap<(String, Origin), (u64, Arc<ModelInfo>)>,
    lru: BTreeMap<u64, (String, Origin)>,
    tick: u64,
    /// Bumped whenever live results are dropped, so a result read meanwhile isn't kept.
    generation: u64,
}

impl InfoCache {
    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn get(&mut self, path: &str, origin: &Origin) -> Option<Arc<ModelInfo>> {
        let key = (path.to_owned(), origin.clone());
        let (seq, info) = self.entries.get_mut(&key)?;
        self.lru.remove(seq);
        self.tick += 1;
        *seq = self.tick;
        self.lru.insert(self.tick, key);
        Some(info.clone())
    }

    /// Keeps `info`, unless live results were dropped since `generation` was read.
    pub fn put(&mut self, path: &str, origin: Origin, info: Arc<ModelInfo>, generation: u64) {
        if (matches!(origin, Origin::Live(_)) || info.from_disk > 0)
            && generation != self.generation
        {
            return;
        }
        let key = (path.to_owned(), origin);
        if let Some((old_seq, _)) = self.entries.remove(&key) {
            self.lru.remove(&old_seq);
        }
        while self.entries.len() >= KEPT_INFOS {
            if let Some((_, oldest)) = self.lru.pop_first() {
                self.entries.remove(&oldest);
            } else {
                break;
            }
        }
        self.tick += 1;
        let seq = self.tick;
        self.lru.insert(seq, key.clone());
        self.entries.insert(key, (seq, info));
    }

    /// Drops the results read from the index or work tree, which may have changed,
    /// and a commit's that read gitignored files from disk.
    pub fn forget_live(&mut self) {
        self.generation += 1;
        self.entries.retain(|(_, o), (seq, info)| {
            let keep = matches!(o, Origin::Tree(_)) && info.from_disk == 0;
            if !keep {
                self.lru.remove(seq);
            }
            keep
        });
    }

    /// Drops the results read from `origin`.
    pub fn forget(&mut self, origin: &Origin) {
        self.generation += 1;
        self.entries.retain(|(_, o), (seq, _)| {
            let keep = o != origin;
            if !keep {
                self.lru.remove(seq);
            }
            keep
        });
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn clear(&mut self) {
        self.generation += 1;
        self.entries.clear();
        self.lru.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ModelKind;
    use std::collections::BTreeMap;

    fn info(scale: f32) -> Arc<ModelInfo> {
        Arc::new(ModelInfo {
            kind: ModelKind::Fbx,
            key: None,
            materials: Vec::new(),
            remaps: BTreeMap::new(),
            scale,
            scene: None,
            from_disk: 0,
            models: BTreeMap::new(),
        })
    }

    #[test]
    fn keeps_recent_results_and_drops_live_ones_on_request() {
        let tree = Origin::Tree(gix::ObjectId::empty_tree(gix::hash::Kind::Sha1));
        let live = Origin::Live("worktree");
        let mut cache = InfoCache::default();
        let g = cache.generation();
        cache.put("a.fbx", tree.clone(), info(1.0), g);
        cache.put("a.fbx", live.clone(), info(2.0), g);
        assert_eq!(cache.get("a.fbx", &tree).unwrap().scale, 1.0);
        assert_eq!(cache.get("a.fbx", &live).unwrap().scale, 2.0);
        assert!(cache.get("b.fbx", &tree).is_none());

        cache.forget_live();
        assert!(cache.get("a.fbx", &live).is_none());
        assert_eq!(cache.len(), 1);
        cache.put("a.fbx", live.clone(), info(3.0), g);
        assert!(
            cache.get("a.fbx", &live).is_none(),
            "read before the files changed, so not kept"
        );

        let g = cache.generation();
        for i in 0..KEPT_INFOS {
            if i == KEPT_INFOS / 2 {
                cache.get("a.fbx", &tree);
            }
            cache.put(&format!("{i}.fbx"), live.clone(), info(0.0), g);
        }
        assert_eq!(cache.len(), KEPT_INFOS);
        assert!(
            cache.get("a.fbx", &tree).is_some(),
            "used recently, so kept"
        );
        assert!(cache.get("0.fbx", &live).is_none(), "the oldest went first");
    }
}
