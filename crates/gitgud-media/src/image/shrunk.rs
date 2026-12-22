use std::collections::{HashMap, VecDeque};

use gitgud_git::repo::Repo;
use gitgud_git::sync::lock;

/// A prepared texture's place in the memory cache: empty until prepared, then the texture
/// (or `None`: left as is). Locked while it is prepared, so concurrent requests for the
/// same texture (both sides of a compare, a warm-up) wait for one result.
type Slot = std::sync::Arc<std::sync::Mutex<Option<Option<Vec<u8>>>>>;

/// `(repo_key, texture_key)` so clearing one repo's cache leaves other repos warm.
type CacheKey = (u64, u64);

/// Bytes held, insertion order for eviction, and each texture's slot by repo, content hash, size limit and kind.
type ShrunkCache = (usize, VecDeque<CacheKey>, HashMap<CacheKey, Slot>);

/// Evicts oldest idle slots past [`SHRUNK_BUDGET`] or [`SHRUNK_MAX_ENTRIES`].
static SHRUNK: std::sync::LazyLock<std::sync::Mutex<ShrunkCache>> =
    std::sync::LazyLock::new(Default::default);
const SHRUNK_BUDGET: usize = 256 * 1024 * 1024;
const SHRUNK_MAX_ENTRIES: usize = 2048;

pub(super) fn repo_cache_key(repo: &Repo) -> u64 {
    let key = gitgud_git::paths::folder_key(repo.root());
    xxhash_rust::xxh64::xxh64(key.as_os_str().as_encoded_bytes(), 0)
}

/// The memory cache's slot for `key`, made when there is none.
pub(super) fn slot(key: CacheKey) -> Slot {
    let mut cache = lock(&SHRUNK);
    if let Some(s) = cache.2.get(&key) {
        return s.clone();
    }
    let s = Slot::default();
    cache.1.push_back(key);
    cache.2.insert(key, s.clone());
    s
}

/// Counts a just-filled slot's texture against the memory budget and evicts oldest idle entries.
pub(super) fn account(out: Option<&Vec<u8>>) {
    let mut cache = lock(&SHRUNK);
    cache.0 += out.map_or(0, Vec::len);
    let mut checked = cache.1.len();
    while (cache.0 > SHRUNK_BUDGET || cache.2.len() > SHRUNK_MAX_ENTRIES) && checked > 0 {
        checked -= 1;
        let Some(old_key) = cache.1.pop_front() else {
            break;
        };
        let Some(slot) = cache.2.get(&old_key) else {
            continue;
        };
        if std::sync::Arc::strong_count(slot) > 1 {
            cache.1.push_back(old_key);
            continue;
        }
        let evicted_len = {
            match slot.try_lock() {
                Ok(guard) => Some(match guard.as_ref() {
                    Some(Some(bytes)) => bytes.len(),
                    _ => 0,
                }),
                Err(_) => None,
            }
        };
        let Some(evicted_len) = evicted_len else {
            cache.1.push_back(old_key);
            continue;
        };
        cache.0 = cache.0.saturating_sub(evicted_len);
        cache.2.remove(&old_key);
    }
}

/// Removes an empty slot after a failed load so future calls retry cleanly.
fn drop_empty_slot(key: CacheKey, slot: &Slot) {
    let mut cache = lock(&SHRUNK);
    if cache
        .2
        .get(&key)
        .is_some_and(|existing| std::sync::Arc::ptr_eq(existing, slot))
    {
        cache.2.remove(&key);
        cache.1.retain(|&k| k != key);
    }
}

pub(super) struct EmptySlotGuard<'a> {
    pub(super) key: CacheKey,
    pub(super) slot: &'a Slot,
    pub(super) filled: bool,
}

impl Drop for EmptySlotGuard<'_> {
    fn drop(&mut self) {
        if !self.filled {
            drop_empty_slot(self.key, self.slot);
        }
    }
}

/// Drops shrunk textures kept in memory for `repo` without evicting other repos.
pub fn forget_shrunk_for(repo: &Repo) {
    let target = repo_cache_key(repo);
    let mut cache = lock(&SHRUNK);
    let keys: Vec<CacheKey> = cache.2.keys().copied().filter(|k| k.0 == target).collect();
    for key in keys {
        if let Some(slot) = cache.2.remove(&key)
            && let Ok(guard) = slot.try_lock()
            && let Some(Some(bytes)) = guard.as_ref()
        {
            cache.0 = cache.0.saturating_sub(bytes.len());
        }
    }
    cache.1.retain(|k| k.0 != target);
}

#[cfg(test)]
pub(crate) fn forget_shrunk() {
    *lock(&SHRUNK) = Default::default();
}
