//! A latest-wins slot between the UI thread and a sender thread
//! (docs/apps/studio/game-view.md, "Live camera and latency").
//!
//! The UI puts a value every frame; the sender takes the newest when it is
//! free. A value not yet taken is replaced, never queued: however slow the
//! sender (a busy game, a level load), at most one value waits, and it is
//! the newest. [`Latest::counts`] says how many were put and how many were
//! replaced before they were sent.

use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::Duration;

/// What [`Latest::take`] found.
#[derive(Debug, PartialEq)]
pub enum Taken<T> {
    Value(T),
    /// Nothing came within the wait.
    Empty,
    /// [`Latest::close`] was called: the sender ends.
    Closed,
}

#[derive(Debug)]
struct Inner<T> {
    value: Option<T>,
    closed: bool,
    put: u64,
    replaced: u64,
}

/// The slot. Share it in an `Arc`.
#[derive(Debug)]
pub struct Latest<T> {
    inner: Mutex<Inner<T>>,
    ready: Condvar,
}

impl<T> Default for Latest<T> {
    fn default() -> Self {
        Self {
            inner: Mutex::new(Inner { value: None, closed: false, put: 0, replaced: 0 }),
            ready: Condvar::new(),
        }
    }
}

impl<T> Latest<T> {
    fn lock(&self) -> MutexGuard<'_, Inner<T>> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Puts `value`, replacing one still waiting. Whether one was replaced.
    pub fn put(&self, value: T) -> bool {
        let mut inner = self.lock();
        inner.put += 1;
        let replaced = inner.value.replace(value).is_some();
        if replaced {
            inner.replaced += 1;
        }
        drop(inner);
        self.ready.notify_one();
        replaced
    }

    /// The newest value, waiting up to `wait` for one.
    pub fn take(&self, wait: Duration) -> Taken<T> {
        let inner = self.lock();
        let (mut inner, _) = self
            .ready
            .wait_timeout_while(inner, wait, |i| i.value.is_none() && !i.closed)
            .unwrap_or_else(|e| e.into_inner());
        if inner.closed {
            return Taken::Closed;
        }
        inner.value.take().map_or(Taken::Empty, Taken::Value)
    }

    /// Ends the sender: its next [`Latest::take`] answers [`Taken::Closed`].
    pub fn close(&self) {
        self.lock().closed = true;
        self.ready.notify_all();
    }

    /// Values waiting: 0 or 1, never more.
    pub fn waiting(&self) -> usize {
        usize::from(self.lock().value.is_some())
    }

    /// `(put, replaced)`: values put, and those replaced before a take.
    pub fn counts(&self) -> (u64, u64) {
        let inner = self.lock();
        (inner.put, inner.replaced)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::time::Instant;

    #[test]
    fn the_newest_wins_and_nothing_queues() {
        let slot = Latest::default();
        for n in 0..100 {
            slot.put(n);
            assert!(slot.waiting() <= 1);
        }
        assert_eq!(slot.take(Duration::ZERO), Taken::Value(99));
        assert_eq!(slot.counts(), (100, 99));
        assert_eq!(slot.take(Duration::ZERO), Taken::Empty);
    }

    #[test]
    fn a_slow_sender_sends_only_the_newest_of_each_burst() {
        let slot = Arc::new(Latest::default());
        let sender = {
            let slot = Arc::clone(&slot);
            std::thread::spawn(move || {
                let mut sent = Vec::new();
                loop {
                    match slot.take(Duration::from_secs(5)) {
                        Taken::Value(v) => {
                            sent.push(v);
                            // A slow game: each send takes a while.
                            std::thread::sleep(Duration::from_millis(20));
                        }
                        Taken::Empty => {}
                        Taken::Closed => return sent,
                    }
                }
            })
        };
        for n in 0..200u32 {
            slot.put(n);
            std::thread::sleep(Duration::from_millis(1));
        }
        // The last value is taken before the close.
        let until = Instant::now() + Duration::from_secs(5);
        while slot.waiting() > 0 && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(1));
        }
        std::thread::sleep(Duration::from_millis(40));
        slot.close();
        let sent = sender.join().unwrap();
        assert_eq!(sent.last(), Some(&199), "the newest is always sent");
        assert!(sent.len() < 100, "a slow sender skips the stale ones: sent {}", sent.len());
        assert!(sent.windows(2).all(|w| w[0] < w[1]), "never an older value after a newer one");
        let (put, replaced) = slot.counts();
        assert_eq!(put, 200);
        assert_eq!(replaced, 200 - sent.len() as u64);
    }

    #[test]
    fn close_wakes_a_waiting_sender() {
        let slot = Arc::new(Latest::<u8>::default());
        let waiter = {
            let slot = Arc::clone(&slot);
            std::thread::spawn(move || slot.take(Duration::from_secs(30)))
        };
        std::thread::sleep(Duration::from_millis(20));
        let t0 = Instant::now();
        slot.close();
        assert_eq!(waiter.join().unwrap(), Taken::Closed);
        assert!(t0.elapsed() < Duration::from_secs(5));
    }
}
