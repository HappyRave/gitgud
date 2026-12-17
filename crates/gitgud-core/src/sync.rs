use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

/// `mutex`, also after a panic elsewhere poisoned it: gitgud's locks guard caches, lists and
/// "one at a time", which a panic leaves usable.
pub fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Bounded thread pool for blocking I/O and subprocess `par_iter` work so it never starves
/// CPU-bound graph, YAML, or image decoding on the global rayon pool.
pub(crate) fn io_pool() -> &'static rayon::ThreadPool {
    static POOL: LazyLock<rayon::ThreadPool> = LazyLock::new(|| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(6)
            .thread_name(|i| format!("gitgud-io-{i}"))
            .build()
            .expect("io thread pool")
    });
    &POOL
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_elsewhere_does_not_close_the_lock() {
        let m = Mutex::new(1);
        std::thread::scope(|s| {
            let _ = s
                .spawn(|| {
                    let _held = m.lock().unwrap();
                    panic!("on purpose");
                })
                .join();
        });
        assert!(m.is_poisoned());
        *lock(&m) += 1;
        assert_eq!(*lock(&m), 2);
    }
}
