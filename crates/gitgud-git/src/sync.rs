use std::sync::atomic::{AtomicUsize, Ordering};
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

#[derive(Default)]
struct CoalescedState {
    running: bool,
    asked: bool,
}

/// Work asked for in bursts: one run at a time, and one more after it when it was asked
/// for again meanwhile.
#[derive(Default)]
pub struct Coalesced {
    state: Mutex<CoalescedState>,
}

struct FinishRun<'a>(&'a Mutex<CoalescedState>);

impl Drop for FinishRun<'_> {
    fn drop(&mut self) {
        let mut s = lock(self.0);
        s.running = false;
        s.asked = false;
    }
}

impl Coalesced {
    /// Asks for a run. `true` when the caller has to start [`Coalesced::run`]; otherwise
    /// the run under way takes the request.
    #[must_use]
    pub fn ask(&self) -> bool {
        let mut s = lock(&self.state);
        s.asked = true;
        if s.running {
            return false;
        }
        s.running = true;
        true
    }

    /// Runs `f` until nobody asked for another run while it ran.
    pub fn run(&self, mut f: impl FnMut()) {
        let mut guard = FinishRun(&self.state);
        loop {
            lock(&self.state).asked = false;
            f();
            let mut s = lock(&self.state);
            if !s.asked {
                s.running = false;
                // Avoid clearing state again in drop after releasing running.
                std::mem::forget(guard);
                return;
            }
            let _ = &mut guard;
        }
    }
}

/// Both results, `b` on a thread of its own when `apart`: unlike [`rayon::join`], nothing
/// queued on a shared pool holds it up. A panic in either goes on to the caller.
pub fn join<A, B: Send>(
    apart: bool,
    a: impl FnOnce() -> A,
    b: impl FnOnce() -> B + Send,
) -> (A, B) {
    if !apart {
        return (a(), b());
    }
    std::thread::scope(|s| {
        let b = s.spawn(b);
        let a = a();
        (a, b.join().unwrap_or_else(|p| std::panic::resume_unwind(p)))
    })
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
    fn joins_on_this_thread_or_apart_and_passes_a_panic_on() {
        let here = std::thread::current().id();
        let thread = || std::thread::current().id();
        assert_eq!(join(false, thread, thread), (here, here));
        let (a, b) = join(true, thread, thread);
        assert_eq!(a, here);
        assert_ne!(b, here);

        let joined = std::panic::catch_unwind(|| join(true, || (), || panic!("the second")));
        let why = joined.unwrap_err().downcast::<&str>().unwrap();
        assert_eq!(*why, "the second");
    }

    #[test]
    fn a_panic_on_one_item_reaches_the_caller() {
        let mapped = std::panic::catch_unwind(|| {
            map_bounded(&[1, 2, 3], 2, |n| assert_ne!(*n, 2, "item two"));
        });
        let why = mapped.unwrap_err().downcast::<String>().unwrap();
        assert!(why.contains("item two"), "{why}");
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
    fn a_panic_in_coalesced_run_leaves_it_usable() {
        let work = Coalesced::default();
        assert!(work.ask());
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            work.run(|| panic!("boom"));
        }));
        assert!(res.is_err());
        assert!(work.ask(), "usable after panic");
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
