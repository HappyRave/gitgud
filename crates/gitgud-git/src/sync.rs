use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

/// `mutex`, also after a panic elsewhere poisoned it: gitgud's locks guard caches, lists and
/// "one at a time", which a panic leaves usable.
pub fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Bounded thread pool for blocking I/O and subprocess `par_iter` work so it never starves
/// CPU-bound graph, YAML, or image decoding on the global rayon pool.
pub fn io_pool() -> &'static rayon::ThreadPool {
    static POOL: LazyLock<rayon::ThreadPool> = LazyLock::new(|| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(6)
            .thread_name(|i| format!("gitgud-io-{i}"))
            .build()
            .expect("io thread pool")
    });
    &POOL
}

/// Work asked for in bursts: one run at a time, and one more after it when it was asked
/// for again meanwhile.
#[derive(Default)]
pub struct Coalesced {
    running: AtomicBool,
    asked: AtomicBool,
}

impl Coalesced {
    /// Asks for a run. `true` when the caller has to start [`Coalesced::run`]; otherwise
    /// the run under way takes the request.
    #[must_use]
    pub fn ask(&self) -> bool {
        self.asked.store(true, Ordering::Release);
        !self.running.swap(true, Ordering::AcqRel)
    }

    /// Runs `f` until nobody asked for another run while it ran.
    pub fn run(&self, mut f: impl FnMut()) {
        loop {
            self.asked.store(false, Ordering::Release);
            f();
            if self.asked.load(Ordering::Acquire) {
                continue;
            }
            self.running.store(false, Ordering::Release);
            if !self.asked.load(Ordering::Acquire) || self.running.swap(true, Ordering::AcqRel) {
                return;
            }
        }
    }
}

/// `f` of every item, at most `threads` at a time and in the items' order: for work that
/// waits on processes, disks or servers. A panic in `f` goes on to the caller.
pub fn map_bounded<T: Sync, R: Send>(
    items: &[T],
    threads: usize,
    f: impl Fn(&T) -> R + Sync,
) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let work = || {
        let mut done = Vec::new();
        loop {
            let i = next.fetch_add(1, Ordering::Relaxed);
            let Some(item) = items.get(i) else {
                return done;
            };
            done.push((i, f(item)));
        }
    };
    let mut done: Vec<(usize, R)> = std::thread::scope(|s| {
        let running: Vec<_> = (0..threads.min(items.len()))
            .map(|_| s.spawn(work))
            .collect();
        running
            .into_iter()
            .flat_map(|t| t.join().unwrap_or_else(|p| std::panic::resume_unwind(p)))
            .collect()
    });
    done.sort_unstable_by_key(|(i, _)| *i);
    done.into_iter().map(|(_, r)| r).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_in_order_on_no_more_threads_than_asked() {
        let (running, most) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let items: Vec<u64> = (0..20).collect();
        let out = map_bounded(&items, 3, |n| {
            most.fetch_max(running.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
            std::thread::sleep(std::time::Duration::from_millis(5 - n % 5));
            running.fetch_sub(1, Ordering::SeqCst);
            n * 2
        });
        assert_eq!(out, items.iter().map(|n| n * 2).collect::<Vec<_>>());
        assert!((1..=3).contains(&most.into_inner()));
        assert!(map_bounded(&[] as &[u64], 3, |n| *n).is_empty());
    }

    #[test]
    fn a_burst_of_requests_runs_once_more_after_the_run_under_way() {
        let work = Coalesced::default();
        assert!(work.ask());
        assert!(!work.ask(), "one run is due already");
        let mut runs = 0;
        work.run(|| {
            runs += 1;
            if runs == 1 {
                assert!(!work.ask());
                assert!(!work.ask());
            }
        });
        assert_eq!(runs, 2);
        assert!(work.ask(), "idle again");
    }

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
