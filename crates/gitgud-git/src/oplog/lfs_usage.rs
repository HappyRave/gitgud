use std::collections::{HashMap, HashSet};
use std::fs;

use super::{Entry, State};
use crate::repo::Repo;
use crate::sync::lock;

const MAX_LFS_POINTER_BYTES: u64 = 512;

/// Bytes of local LFS objects only the op log still names: in all, and what pruning
/// the oldest `prune_end` entries would free.
pub(super) fn oplog_only_lfs_bytes(repo: &Repo, entries: &[Entry], prune_end: usize) -> (u64, u64) {
    let gix = &repo.gix();
    if !repo.lfs_objects().is_dir() {
        return (0, 0);
    }

    let mut blob_cache: HashMap<gix::ObjectId, Option<String>> = HashMap::new();
    let mut prunable_trees_seen = HashSet::new();
    let mut kept_trees_seen = HashSet::new();
    let mut prunable_oids = HashSet::new();
    let mut kept_oids = HashSet::new();

    for e in &entries[..prune_end] {
        collect_state_lfs_oids(
            gix,
            &e.before,
            &mut prunable_trees_seen,
            &mut blob_cache,
            &mut prunable_oids,
        );
        collect_state_lfs_oids(
            gix,
            &e.after,
            &mut prunable_trees_seen,
            &mut blob_cache,
            &mut prunable_oids,
        );
    }
    for e in &entries[prune_end..] {
        collect_state_lfs_oids(
            gix,
            &e.before,
            &mut kept_trees_seen,
            &mut blob_cache,
            &mut kept_oids,
        );
        collect_state_lfs_oids(
            gix,
            &e.after,
            &mut kept_trees_seen,
            &mut blob_cache,
            &mut kept_oids,
        );
    }

    let mut snapshot_sizes: HashMap<String, u64> = HashMap::new();
    for oid in prunable_oids.iter().chain(kept_oids.iter()) {
        if snapshot_sizes.contains_key(oid) || oid.len() < 4 {
            continue;
        }
        if let Ok(meta) = fs::metadata(crate::lfs::lfs_object_path(repo, oid))
            && meta.is_file()
        {
            snapshot_sizes.insert(oid.clone(), meta.len());
        }
    }
    if snapshot_sizes.is_empty() {
        return (0, 0);
    }

    // Cheap check first: remove any LFS OIDs still present in `.git/index`.
    let mut still_wanted: HashSet<String> = snapshot_sizes.keys().cloned().collect();
    if let Ok(index) = repo.cached_index() {
        for entry in index.entries() {
            if let Some(oid) = blob_lfs_oid(gix, entry.id, &mut blob_cache) {
                still_wanted.remove(&oid);
                if still_wanted.is_empty() {
                    return (0, 0);
                }
            }
        }
    }

    // Walking history is the slow part; cache per-OID reachability by non-gitgud ref tips
    // (never invalidated on unrelated `.git/index` or `.git/config` mtime changes).
    #[derive(Default)]
    struct OplogOnlyLfsCache(Option<(u64, HashMap<String, bool>)>);

    let key = ref_tips_key(gix);
    let cache_slot = repo.caches.get::<OplogOnlyLfsCache>();
    let mut cached_map = {
        let kept = lock(&cache_slot);
        match kept.0.as_ref() {
            Some((k, map)) if *k == key => map.clone(),
            _ => HashMap::new(),
        }
    };
    let uncached: HashSet<String> = still_wanted
        .iter()
        .filter(|oid| !cached_map.contains_key(*oid))
        .cloned()
        .collect();
    if !uncached.is_empty() {
        let still_unreachable = unreachable_lfs_refs(gix, uncached.clone(), &mut blob_cache);
        let mut kept = lock(&cache_slot);
        if !matches!(kept.0.as_ref(), Some((k, _)) if *k == key) {
            kept.0 = Some((key, HashMap::new()));
        }
        let (_, map) = kept.0.as_mut().expect("just set");
        for oid in uncached {
            map.insert(oid.clone(), !still_unreachable.contains(&oid));
        }
        cached_map = map.clone();
    }

    let remaining: HashSet<String> = still_wanted
        .into_iter()
        .filter(|oid| !cached_map.get(oid).copied().unwrap_or(false))
        .collect();

    let total_lfs: u64 = remaining
        .iter()
        .filter_map(|oid| snapshot_sizes.get(oid))
        .copied()
        .sum();
    let reclaimable_lfs: u64 = remaining
        .iter()
        .filter(|oid| prunable_oids.contains(*oid) && !kept_oids.contains(*oid))
        .filter_map(|oid| snapshot_sizes.get(oid))
        .copied()
        .sum();
    (total_lfs, reclaimable_lfs)
}

/// Hash of non-`refs/gitgud/` ref targets + HEAD tip (independent of index/config mtime).
fn ref_tips_key(gix: &gix::Repository) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let mut tips: Vec<(String, String)> = Vec::new();
    if let Ok(refs) = gix.references()
        && let Ok(iter) = refs.all()
    {
        for r in iter.flatten() {
            if r.name().as_bstr().starts_with(b"refs/gitgud/") {
                continue;
            }
            tips.push((r.name().as_bstr().to_string(), format!("{:?}", r.target())));
        }
    }
    tips.sort();
    tips.hash(&mut h);
    gix.head_id().ok().map(|id| id.detach()).hash(&mut h);
    h.finish()
}

/// Which of `remaining` (LFS oids) no non-`refs/gitgud/` ref's history reaches.
/// Checks tip trees breadth-first before walking older parent commits.
fn unreachable_lfs_refs(
    gix: &gix::Repository,
    mut remaining: HashSet<String>,
    blob_cache: &mut HashMap<gix::ObjectId, Option<String>>,
) -> HashSet<String> {
    let mut commit_queue = std::collections::VecDeque::new();
    let mut live_tree_stack = Vec::new();
    if let Ok(head_id) = gix.head_id() {
        commit_queue.push_back(head_id.detach());
    }
    if let Ok(refs) = gix.references()
        && let Ok(iter) = refs.all()
    {
        for mut r in iter.flatten() {
            if r.name().as_bstr().starts_with(b"refs/gitgud/") {
                continue;
            }
            let Ok(id) = r.peel_to_id() else {
                continue;
            };
            let oid = id.detach();
            let Ok(header) = gix.find_header(oid) else {
                continue;
            };
            match header.kind() {
                gix::object::Kind::Commit => commit_queue.push_back(oid),
                gix::object::Kind::Tree => live_tree_stack.push(oid),
                gix::object::Kind::Blob => {
                    if let Some(lfs_oid) = blob_lfs_oid(gix, oid, blob_cache) {
                        remaining.remove(&lfs_oid);
                    }
                }
                gix::object::Kind::Tag => {}
            }
        }
    }

    let mut visited_commits = HashSet::new();
    let mut live_trees_seen = HashSet::new();
    if !remaining.is_empty() && !live_tree_stack.is_empty() {
        walk_trees_for_lfs(
            gix,
            &mut live_tree_stack,
            &mut live_trees_seen,
            blob_cache,
            |lfs_oid| {
                remaining.remove(lfs_oid);
                !remaining.is_empty()
            },
        );
    }
    while let Some(commit_id) = commit_queue.pop_front() {
        if remaining.is_empty() {
            break;
        }
        if !visited_commits.insert(commit_id) {
            continue;
        }
        let Ok(commit) = gix.find_commit(commit_id) else {
            continue;
        };
        if let Ok(tree_id) = commit.tree_id() {
            live_tree_stack.push(tree_id.detach());
            walk_trees_for_lfs(
                gix,
                &mut live_tree_stack,
                &mut live_trees_seen,
                blob_cache,
                |lfs_oid| {
                    remaining.remove(lfs_oid);
                    !remaining.is_empty()
                },
            );
            if remaining.is_empty() {
                break;
            }
        }
        for parent_id in commit.parent_ids() {
            commit_queue.push_back(parent_id.detach());
        }
    }
    remaining
}

fn collect_state_lfs_oids(
    gix: &gix::Repository,
    state: &State,
    seen_trees: &mut HashSet<gix::ObjectId>,
    blob_cache: &mut HashMap<gix::ObjectId, Option<String>>,
    out: &mut HashSet<String>,
) {
    let Some(tree_hex) = &state.worktree else {
        return;
    };
    let Ok(tree_id) = gix::ObjectId::from_hex(tree_hex.as_bytes()) else {
        return;
    };
    let mut stack = vec![tree_id];
    walk_trees_for_lfs(gix, &mut stack, seen_trees, blob_cache, |oid| {
        out.insert(oid.to_owned());
        true
    });
}

fn walk_trees_for_lfs(
    gix: &gix::Repository,
    tree_stack: &mut Vec<gix::ObjectId>,
    seen_trees: &mut HashSet<gix::ObjectId>,
    blob_cache: &mut HashMap<gix::ObjectId, Option<String>>,
    mut on_lfs: impl FnMut(&str) -> bool,
) {
    while let Some(tree_id) = tree_stack.pop() {
        if !seen_trees.insert(tree_id) {
            continue;
        }
        let Ok(tree) = gix.find_tree(tree_id) else {
            continue;
        };
        for entry in tree.iter().flatten() {
            if entry.mode().is_tree() {
                tree_stack.push(entry.object_id());
            } else if entry.mode().is_blob()
                && let Some(oid) = blob_lfs_oid(gix, entry.object_id(), blob_cache)
                && !on_lfs(&oid)
            {
                return;
            }
        }
    }
}

fn blob_lfs_oid(
    gix: &gix::Repository,
    id: gix::ObjectId,
    blob_cache: &mut HashMap<gix::ObjectId, Option<String>>,
) -> Option<String> {
    if let Some(cached) = blob_cache.get(&id) {
        return cached.clone();
    }
    let header_ok = gix
        .find_header(id)
        .is_ok_and(|h| h.kind() == gix::object::Kind::Blob && h.size() <= MAX_LFS_POINTER_BYTES);
    let parsed = if header_ok {
        gix.find_blob(id)
            .ok()
            .and_then(|blob| crate::lfs::parse_lfs_pointer(&blob.data).map(|(oid, _)| oid))
    } else {
        None
    };
    blob_cache.insert(id, parsed.clone());
    parsed
}
