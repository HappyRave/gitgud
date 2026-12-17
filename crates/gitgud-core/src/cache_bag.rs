use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crate::sync::lock;

struct CacheSlot {
    value: Arc<dyn Any + Send + Sync>,
    clear: fn(&dyn Any),
    carry_over: Option<fn(&dyn Any, &CacheBag, bool)>,
    unity: bool,
}

/// Heterogeneous, lazy cache storage for a `Repo`.
///
/// Never holds the outer slot map mutex while locking an inner `Mutex<T>`.
#[derive(Default)]
pub(crate) struct CacheBag {
    slots: Mutex<HashMap<TypeId, CacheSlot>>,
}

impl CacheBag {
    pub(crate) fn get<T: Default + Send + 'static>(&self) -> Arc<Mutex<T>> {
        self.get_inner::<T>(false, None)
    }

    pub(crate) fn get_unity<T: Default + Send + 'static>(&self) -> Arc<Mutex<T>> {
        self.get_inner::<T>(true, None)
    }

    pub(crate) fn get_carry<T: Default + Clone + Send + 'static>(
        &self,
        unity: bool,
    ) -> Arc<Mutex<T>> {
        self.get_inner::<T>(unity, Some(carry_slot::<T>))
    }

    pub(crate) fn peek<T: Send + 'static>(&self) -> Option<Arc<Mutex<T>>> {
        let slots = lock(&self.slots);
        let value = slots.get(&TypeId::of::<T>())?.value.clone();
        drop(slots);
        value.downcast::<Mutex<T>>().ok()
    }

    pub(crate) fn clear_all(&self) {
        let ops: Vec<_> = {
            let slots = lock(&self.slots);
            slots.values().map(|s| (s.value.clone(), s.clear)).collect()
        };
        for (value, clear) in ops {
            clear(&*value);
        }
    }

    pub(crate) fn clear_unity(&self) {
        let ops: Vec<_> = {
            let slots = lock(&self.slots);
            slots
                .values()
                .filter(|s| s.unity)
                .map(|s| (s.value.clone(), s.clear))
                .collect()
        };
        for (value, clear) in ops {
            clear(&*value);
        }
    }

    pub(crate) fn carry_over_from(&self, old: &CacheBag) {
        let ops: Vec<_> = {
            let slots = lock(&old.slots);
            slots
                .values()
                .filter_map(|s| s.carry_over.map(|f| (s.value.clone(), f, s.unity)))
                .collect()
        };
        for (value, carry, unity) in ops {
            carry(&*value, self, unity);
        }
    }

    fn get_inner<T: Default + Send + 'static>(
        &self,
        unity: bool,
        carry_over: Option<fn(&dyn Any, &CacheBag, bool)>,
    ) -> Arc<Mutex<T>> {
        let value = {
            let mut slots = lock(&self.slots);
            slots
                .entry(TypeId::of::<T>())
                .or_insert_with(|| CacheSlot {
                    value: Arc::new(Mutex::new(T::default())),
                    clear: clear_slot::<T>,
                    carry_over,
                    unity,
                })
                .value
                .clone()
        };
        value
            .downcast::<Mutex<T>>()
            .expect("cache slot TypeId matches Mutex<T>")
    }
}

fn clear_slot<T: Default + Send + 'static>(any: &dyn Any) {
    if let Some(mutex) = any.downcast_ref::<Mutex<T>>() {
        *lock(mutex) = T::default();
    }
}

fn carry_slot<T: Default + Clone + Send + 'static>(
    old_any: &dyn Any,
    target: &CacheBag,
    unity: bool,
) {
    let Some(old_mutex) = old_any.downcast_ref::<Mutex<T>>() else {
        return;
    };
    let kept = lock(old_mutex).clone();
    let dst = target.get_carry::<T>(unity);
    *lock(&dst) = kept;
}

#[cfg(test)]
mod tests {
    use super::CacheBag;
    use crate::sync::lock;

    #[derive(Default, Clone, Debug, PartialEq, Eq)]
    struct CounterCache(usize);

    #[derive(Default, Clone, Debug, PartialEq, Eq)]
    struct UnityCache(Vec<&'static str>);

    #[test]
    fn creates_slots_lazily_and_clears_by_kind() {
        let bag = CacheBag::default();
        assert!(bag.peek::<CounterCache>().is_none());

        lock(&bag.get::<CounterCache>()).0 = 7;
        lock(&bag.get_unity::<UnityCache>()).0.push("a");
        assert_eq!(lock(&bag.peek::<CounterCache>().unwrap()).0, 7);

        bag.clear_unity();
        assert_eq!(lock(&bag.get::<CounterCache>()).0, 7);
        assert!(lock(&bag.get_unity::<UnityCache>()).0.is_empty());

        bag.clear_all();
        assert_eq!(lock(&bag.get::<CounterCache>()).0, 0);
    }

    #[test]
    fn carries_over_marked_slots_between_bags() {
        let old = CacheBag::default();
        lock(&old.get_carry::<UnityCache>(true)).0 = vec!["kept"];
        lock(&old.get::<CounterCache>()).0 = 42;

        let next = CacheBag::default();
        next.carry_over_from(&old);
        assert_eq!(lock(&next.get_carry::<UnityCache>(true)).0, vec!["kept"]);
        assert_eq!(lock(&next.get::<CounterCache>()).0, 0);
    }
}
