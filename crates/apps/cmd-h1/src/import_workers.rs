//! Bound the number of decoded maps or assets in memory. The import thread
//! reads input and updates the store in source order, so hashes, variant
//! choices and diagnostics are independent of worker completion order.

use std::collections::VecDeque;
use std::sync::{Mutex, mpsc};
use std::thread;

// Structure and map conversion recurse deeper than a default worker stack.
const STACK: usize = 64 << 20;

pub(crate) fn ordered<T: Send, U: Send, E>(
    items: impl IntoIterator<Item = T>,
    limit: usize,
    work: impl Fn(T) -> U + Sync,
    mut emit: impl FnMut(U) -> Result<(), E>,
) -> Result<(), E> {
    let items = items.into_iter();
    let width = thread::available_parallelism()
        .map_or(1, usize::from)
        .min(limit)
        .min(items.size_hint().1.unwrap_or(limit));
    if width < 2 {
        for item in items {
            emit(work(item))?;
        }
        return Ok(());
    }
    let (tx, rx) = mpsc::channel::<(T, mpsc::SyncSender<U>)>();
    let jobs = Mutex::new(rx);
    thread::scope(|scope| {
        // Drop the sender before the scope joins, including on early return.
        let tx = tx;
        for _ in 0..width {
            thread::Builder::new()
                .stack_size(STACK)
                .spawn_scoped(scope, || {
                    loop {
                        let job = jobs.lock().expect("import queue").recv();
                        let Ok((item, reply)) = job else { break };
                        if reply.send(work(item)).is_err() {
                            break;
                        }
                    }
                })
                .expect("spawning an import worker");
        }
        let mut pending = VecDeque::with_capacity(width);
        for item in items {
            let (reply, result) = mpsc::sync_channel(1);
            tx.send((item, reply)).expect("import queue closed");
            pending.push_back(result);
            if pending.len() == width {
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
