//! Several maps read at once. Each holds a whole level in memory, so the
//! caller says how many.
#[cfg(not(target_arch = "wasm32"))]
use std::sync::Mutex;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::atomic::{AtomicUsize, Ordering};

/// `job` for each of `0..count`, in order: at most `at_once` together, and
/// no more than the machine has cores.
#[cfg(not(target_arch = "wasm32"))]
pub fn side_by_side<T: Send>(
    at_once: usize,
    count: usize,
    job: impl Fn(usize) -> T + Sync,
) -> Vec<T> {
    let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
    let next = AtomicUsize::new(0);
    let done: Vec<Mutex<Option<T>>> = (0..count).map(|_| Mutex::new(None)).collect();
    std::thread::scope(|scope| {
        for _ in 0..cores.min(at_once.max(1)).min(count) {
            scope.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(place) = done.get(i) else { break };
                    let result = job(i);
                    *place.lock().unwrap_or_else(|e| e.into_inner()) = Some(result);
                }
            });
        }
    });
    done.into_iter()
        .filter_map(|d| d.into_inner().unwrap_or_else(|e| e.into_inner()))
        .collect()
}

/// `job` for each of `0..count`, one after the other: a page has one thread.
#[cfg(target_arch = "wasm32")]
pub fn side_by_side<T: Send>(
    _at_once: usize,
    count: usize,
    job: impl Fn(usize) -> T + Sync,
) -> Vec<T> {
    (0..count).map(job).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_read_at_once_comes_back_in_order() {
        let of: Vec<usize> = (0..50).map(|i| i * 3).collect();
        assert_eq!(side_by_side(4, 50, |i| i * 3), of);
        // None asked for still reads one at a time.
        assert_eq!(side_by_side(0, 2, |i| i), [0, 1]);
        assert!(side_by_side(4, 0, |i| i).is_empty());
    }
}
