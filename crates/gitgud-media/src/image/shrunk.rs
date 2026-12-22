use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, LazyLock, Mutex};

use gitgud_git::repo::Repo;
use gitgud_git::sync::lock;

/// A prepared texture's place in the memory cache: empty until prepared, then the texture
/// (or `None`: left as is). Locked while it is prepared, so concurrent requests for the
/// same texture (both sides of a compare, a warm-up) wait for one result.
pub(super) type Slot = Arc<Mutex<Option<Option<Vec<u8>>>>>;

/// `(repo_key, texture_key)` so clearing one repo's cache leaves other repos warm.
type CacheKey = (u64, u64);

struct Entry {
    slot: Slot,
    /// What the filled slot counts against the budget.
    bytes: usize,
}

/// Textures by repo, content hash, size limit and kind.
#[derive(Default)]
struct ShrunkCache {
    bytes: usize,
    /// Insertion order, for eviction.
    order: VecDeque<CacheKey>,
    entries: HashMap<CacheKey, Entry>,
}

/// Evicts oldest idle slots past [`SHRUNK_BUDGET`] or [`SHRUNK_MAX_ENTRIES`].
static SHRUNK: LazyLock<Mutex<ShrunkCache>> = LazyLock::new(Default::default);
const SHRUNK_BUDGET: usize = 256 * 1024 * 1024;
const SHRUNK_MAX_ENTRIES: usize = 2048;

impl ShrunkCache {
    fn slot(&mut self, key: CacheKey) -> Slot {
        if let Some(entry) = self.entries.get(&key) {
            return entry.slot.clone();
        }
        let slot = Slot::default();
        self.order.push_back(key);
        self.entries.insert(
            key,
            Entry {
                slot: slot.clone(),
                bytes: 0,
            },
        );
        slot
    }

    fn holds(&self, key: CacheKey, slot: &Slot) -> bool {
        self.entries
            .get(&key)
            .is_some_and(|entry| Arc::ptr_eq(&entry.slot, slot))
    }

    /// Nothing is counted for a slot forgotten while it was being filled.
    fn account(&mut self, key: CacheKey, slot: &Slot, bytes: usize) {
        if !self.holds(key, slot) {
            return;
        }
        if let Some(entry) = self.entries.get_mut(&key) {
            self.bytes += bytes;
            entry.bytes += bytes;
        }
        let mut checked = self.order.len();
        while (self.bytes > SHRUNK_BUDGET || self.entries.len() > SHRUNK_MAX_ENTRIES) && checked > 0
        {
            checked -= 1;
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            let Some(entry) = self.entries.get(&oldest) else {
                continue;
            };
            if Arc::strong_count(&entry.slot) > 1 {
                self.order.push_back(oldest);
            } else {
                self.remove(oldest);
            }
        }
    }

    fn remove(&mut self, key: CacheKey) {
        if let Some(entry) = self.entries.remove(&key) {
            self.bytes -= entry.bytes;
        }
    }

    fn forget_repo(&mut self, repo_key: u64) {
        let keys: Vec<CacheKey> = self
            .entries
            .keys()
            .copied()
            .filter(|k| k.0 == repo_key)
            .collect();
        for key in keys {
            self.remove(key);
        }
        self.order.retain(|k| k.0 != repo_key);
    }
}

pub(super) fn repo_cache_key(repo: &Repo) -> u64 {
    let key = gitgud_git::paths::folder_key(repo.root());
    xxhash_rust::xxh64::xxh64(key.as_os_str().as_encoded_bytes(), 0)
}

/// The memory cache's slot for `key`, made when there is none.
pub(super) fn slot(key: CacheKey) -> Slot {
    lock(&SHRUNK).slot(key)
}

/// Counts a just-filled `slot`'s texture against the memory budget and evicts the oldest idle ones.
pub(super) fn account(key: CacheKey, slot: &Slot, out: Option<&Vec<u8>>) {
    lock(&SHRUNK).account(key, slot, out.map_or(0, Vec::len));
}

pub(super) struct EmptySlotGuard<'a> {
    pub(super) key: CacheKey,
    pub(super) slot: &'a Slot,
    pub(super) filled: bool,
}

/// Removes an empty slot after a failed load, so later calls try again.
impl Drop for EmptySlotGuard<'_> {
    fn drop(&mut self) {
        let mut cache = lock(&SHRUNK);
        if !self.filled && cache.holds(self.key, self.slot) {
            cache.remove(self.key);
            cache.order.retain(|&k| k != self.key);
        }
    }
}

/// Drops shrunk textures kept in memory for `repo` without evicting other repos.
pub fn forget_shrunk_for(repo: &Repo) {
    lock(&SHRUNK).forget_repo(repo_cache_key(repo));
}

#[cfg(test)]
pub(crate) fn forget_shrunk() {
    *lock(&SHRUNK) = Default::default();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_texture_forgotten_while_it_was_prepared_isnt_counted() {
        let mut cache = ShrunkCache::default();
        let (mine, other) = ((1, 7), (2, 7));
        let preparing = cache.slot(mine);
        cache.forget_repo(1);
        cache.account(mine, &preparing, 100);
        assert_eq!(cache.bytes, 0);

        let again = cache.slot(mine);
        cache.account(mine, &preparing, 100);
        assert_eq!(
            cache.bytes, 0,
            "another slot has its key now, still unfilled"
        );
        cache.account(mine, &again, 40);
        let theirs = cache.slot(other);
        cache.account(other, &theirs, 5);
        assert_eq!(cache.bytes, 45);
        cache.forget_repo(1);
        assert_eq!(cache.bytes, 5);
    }

    #[test]
    fn past_the_budget_the_oldest_idle_texture_goes() {
        let mut cache = ShrunkCache::default();
        let half = SHRUNK_BUDGET / 2;
        let busy = cache.slot((1, 1));
        cache.account((1, 1), &busy, half);
        for n in 2..=3 {
            let slot = cache.slot((1, n));
            cache.account((1, n), &slot, half);
        }
        let mut left: Vec<u64> = cache.entries.keys().map(|k| k.1).collect();
        left.sort_unstable();
        assert_eq!(left, [1, 3], "1 is in use, 2 is the oldest idle one");
        assert_eq!(cache.bytes, 2 * half);
    }
}
