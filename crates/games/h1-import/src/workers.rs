//! Bound the number of decoded maps or assets in memory. The import thread
//! reads input and updates the store in source order, so hashes, variant
//! choices and diagnostics are independent of worker completion order.
//!
//! In the browser (`wasm32`) there are no threads: [`ordered`],
//! [`ordered_ahead`] and [`ordered_init`] run each item in order on the
//! caller's thread and [`alongside`] runs its batch before its writer.

use std::collections::VecDeque;
use std::sync::{Mutex, mpsc};
use std::thread;

// Structure and map conversion recurse deeper than a default worker stack.
const STACK: usize = 64 << 20;

/// A single independent batch can overlap store work. Keep the writer
/// on the caller's thread and join before making its receipts visible.
/// The batch may run an ordered queue with only one item, so it needs
/// the same stack as any map worker.
///
/// `wasm32` has no threads: the batch runs first, then the writer, so the
/// results are the same and only the overlap is lost.
pub fn alongside<T: Send, U>(
    batch: impl FnOnce() -> T + Send,
    writer: impl FnOnce() -> U,
) -> std::io::Result<(T, U)> {
    if cfg!(target_arch = "wasm32") {
        let done = batch();
        return Ok((done, writer()));
    }
    thread::scope(|scope| {
        let worker = thread::Builder::new().stack_size(STACK).spawn_scoped(scope, batch)?;
        let written = writer();
        let done = worker.join().unwrap_or_else(|e| std::panic::resume_unwind(e));
        Ok((done, written))
    })
}

pub fn ordered<T: Send, U: Send, E>(
    items: impl IntoIterator<Item = T>,
    limit: usize,
    work: impl Fn(T) -> U + Sync,
    emit: impl FnMut(U) -> Result<(), E>,
) -> Result<(), E> {
    ordered_init(items, limit, || (), |_, item| work(item), emit)
}

/// [`ordered`] with up to `ahead` items in flight rather than one per
/// worker, so an item that takes long at the head of the queue leaves the
/// other workers busy with the ones after it. Each in-flight item's input
/// and result stay in memory until it is emitted.
pub fn ordered_ahead<T: Send, U: Send, E>(
    items: impl IntoIterator<Item = T>,
    limit: usize,
    ahead: usize,
    work: impl Fn(T) -> U + Sync,
    emit: impl FnMut(U) -> Result<(), E>,
) -> Result<(), E> {
    run(items, limit, ahead, || (), |_, item| work(item), emit)
}

/// Each worker owns one reader and its decompressed pages for the run.
/// Only the bounded input and output queues cross thread boundaries.
pub fn ordered_init<T: Send, U: Send, S, E>(
    items: impl IntoIterator<Item = T>,
    limit: usize,
    init: impl Fn() -> S + Sync,
    work: impl Fn(&mut S, T) -> U + Sync,
    emit: impl FnMut(U) -> Result<(), E>,
) -> Result<(), E> {
    run(items, limit, 0, init, work, emit)
}

/// Up to `limit` workers, no more than one per core, and up to `ahead`
/// items in flight, or one per worker if that is more.
fn run<T: Send, U: Send, S, E>(
    items: impl IntoIterator<Item = T>,
    limit: usize,
    ahead: usize,
    init: impl Fn() -> S + Sync,
    work: impl Fn(&mut S, T) -> U + Sync,
    mut emit: impl FnMut(U) -> Result<(), E>,
) -> Result<(), E> {
    let items = items.into_iter();
    // `wasm32` runs every item in order on the caller's thread.
    let cores = if cfg!(target_arch = "wasm32") {
        1
    } else {
        thread::available_parallelism().map_or(1, usize::from)
    };
    let width = cores
        .min(limit)
        .min(items.size_hint().1.unwrap_or(limit));
    if width < 2 {
        if width == 0 && items.size_hint().1 == Some(0) {
            return Ok(());
        }
        let mut state = init();
        for item in items {
            emit(work(&mut state, item))?;
        }
        return Ok(());
    }
    let window = width.max(ahead);
    let (tx, rx) = mpsc::channel::<(T, mpsc::SyncSender<U>)>();
    let jobs = Mutex::new(rx);
    thread::scope(|scope| {
        // Drop the sender before the scope joins, including on early return.
        let tx = tx;
        for _ in 0..width {
            thread::Builder::new()
                .stack_size(STACK)
                .spawn_scoped(scope, || {
                    let mut state = init();
                    loop {
                        let job = jobs.lock().expect("import queue").recv();
                        let Ok((item, reply)) = job else { break };
                        if reply.send(work(&mut state, item)).is_err() {
                            break;
                        }
                    }
                })
                .expect("spawning an import worker");
        }
        let mut pending = VecDeque::with_capacity(window);
        for item in items {
            let (reply, result) = mpsc::sync_channel(1);
            tx.send((item, reply)).expect("import queue closed");
            pending.push_back(result);
            if pending.len() == window {
                let first = pending.pop_front().unwrap();
                emit(first.recv().expect("import worker panicked"))?;
            }
        }
        drop(tx);
        for result in pending {
            emit(result.recv().expect("import worker panicked"))?;
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn independent_batch_overlaps_the_writer_and_joins_on_a_refusal() {
        let (tx, rx) = mpsc::sync_channel(0);
        let (ack, received) = mpsc::sync_channel(0);
        let caller = thread::current().id();
        let (done, written) = alongside(
            move || {
                tx.send(thread::current().id()).unwrap();
                received.recv().unwrap()
            },
            || {
                assert_ne!(caller, rx.recv().unwrap());
                ack.send(42).unwrap();
                Err::<(), _>("refused")
            },
        ).unwrap();
        assert_eq!(done, 42);
        assert_eq!(written, Err("refused"));
    }

    #[test]
    fn serial_reader_persists_between_jobs_and_an_empty_batch_opens_nothing() {
        for jobs in [0, 5] {
            let opened = std::sync::atomic::AtomicUsize::new(0);
            let mut rows = Vec::new();
            ordered_init(
                0..jobs,
                1,
                || {
                    opened.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    0
                },
                |seen, n| {
                    *seen += 1;
                    (n, *seen)
                },
                |row| {
                    rows.push(row);
                    Ok::<_, ()>(())
                },
            )
            .unwrap();
            assert_eq!(opened.into_inner(), usize::from(jobs > 0));
            assert_eq!(rows, (0..jobs).map(|n| (n, n + 1)).collect::<Vec<_>>());
        }
    }

    #[test]
    fn the_reader_stays_bounded_and_the_writer_sees_input_order() {
        for limit in [1, 2, 4] {
            let reads = Cell::new(0);
            let src = (0..25).inspect(|_| reads.set(reads.get() + 1));
            let mut output = Vec::new();
            ordered(
                src,
                limit,
                |n| n * n,
                |value| {
                    assert!(reads.get() - output.len() <= limit);
                    output.push(value);
                    Ok::<_, ()>(())
                },
            )
            .unwrap();
            assert_eq!(output, (0..25).map(|n| n * n).collect::<Vec<_>>());
        }
    }

    #[test]
    fn items_ahead_stay_bounded_and_the_writer_sees_input_order() {
        for (limit, ahead) in [(1, 8), (2, 8), (4, 1), (4, 16)] {
            let reads = Cell::new(0);
            let src = (0..50).inspect(|_| reads.set(reads.get() + 1));
            let mut output = Vec::new();
            ordered_ahead(
                src,
                limit,
                ahead,
                |n| n * n,
                |value| {
                    assert!(reads.get() - output.len() <= ahead.max(limit));
                    output.push(value);
                    Ok::<_, ()>(())
                },
            )
            .unwrap();
            assert_eq!(output, (0..50).map(|n| n * n).collect::<Vec<_>>());
        }
    }

    #[test]
    fn writer_failure_stops_consumption_and_joins_the_workers() {
        let mut written = Vec::new();
        let result = ordered(
            0..100,
            4,
            |n| n,
            |n| {
                if n == 2 {
                    return Err(n);
                }
                written.push(n);
                Ok(())
            },
        );
        assert_eq!(result, Err(2));
        assert_eq!(written, [0, 1]);
    }
}
