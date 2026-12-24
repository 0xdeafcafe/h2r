//! The sim-to-render hand-off (docs/engine/frame-scene/frame-scene.md, section 6).
//! Publish a sealed scene and the resources needed to draw it together.
//! The publisher does not wait for an ordinary scene: the newest replaces
//! one the renderer has not taken, and the replacement is counted. A scene
//! a capture reads back is kept, and with [`KEPT_CAPACITY`] of them waiting
//! the publisher waits for room (at most [`KEPT_WAIT`]), so a clip on a busy
//! machine slows the sim instead of losing frames. A display-paced reader
//! retains the last two **taken** scenes itself.

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;
use timeline::host_clock::Instant;

/// Counts for this render session. A taken scene may still be drawing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub published: u64,
    pub taken: u64,
    /// Replaced by a newer scene before the renderer could take them.
    pub dropped: u64,
    pub waiting: usize,
}

/// Kept scenes (a capture's) the queue holds at most. A kept scene
/// published with this many waiting waits for the render thread to take
/// one.
pub const KEPT_CAPACITY: usize = 8;

/// How long a kept scene waits for room. Past it the scene is published as
/// any other and can be replaced; its capture then fails, rather than a
/// stalled render thread stopping the sim.
pub const KEPT_WAIT: Duration = Duration::from_secs(5);

struct Queue<T> {
    /// Oldest first, each with whether it is kept. Only the newest can be
    /// a scene that is not kept.
    scenes: VecDeque<(T, bool)>,
    published: u64,
    taken: u64,
    dropped: u64,
    disconnected: bool,
}

impl<T> Queue<T> {
    /// Every scene before the newest is kept; the newest may be too.
    fn kept(&self) -> usize {
        self.scenes.len() - usize::from(matches!(self.scenes.back(), Some((_, false))))
    }
}

struct Shared<T> {
    /// Whether a scene must be drawn rather than replaced (a frame a
    /// capture reads back).
    keeps: fn(&T) -> bool,
    queue: Mutex<Queue<T>>,
    changed: Condvar,
}

impl<T> Shared<T> {
    fn lock(&self) -> MutexGuard<'_, Queue<T>> {
        self.queue.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn stats(&self) -> Stats {
        let queue = self.lock();
        Stats {
            published: queue.published,
            taken: queue.taken,
            dropped: queue.dropped,
            waiting: queue.scenes.len(),
        }
    }
}

/// Owned by the sim thread. Dropping it lets the renderer drain and exit.
pub struct Publisher<T>(Arc<Shared<T>>);

/// Owned by the render thread. Once it drops, publishing returns the scene.
pub struct Receiver<T>(Arc<Shared<T>>);

/// The next event for a receiver waiting for a display slot.
pub enum Wait<T> {
    Scene(T),
    Deadline,
    Closed,
}

/// A mailbox whose scenes `keeps` says yes to are not replaced (up to
/// [`KEPT_CAPACITY`] waiting); any other scene is replaced by a newer one.
pub fn channel<T>(keeps: fn(&T) -> bool) -> (Publisher<T>, Receiver<T>) {
    let shared = Arc::new(Shared {
        keeps,
        queue: Mutex::new(Queue {
            scenes: VecDeque::with_capacity(2),
            published: 0,
            taken: 0,
            dropped: 0,
            disconnected: false,
        }),
        changed: Condvar::new(),
    });
    (Publisher(Arc::clone(&shared)), Receiver(shared))
}

impl<T> Publisher<T> {
    /// Hand over a scene, or return it if the render thread has exited.
    /// A scene the renderer has not taken is replaced unless it is kept,
    /// and the replacement counts as dropped (here and in
    /// `timeline::scenes_dropped`). Only a kept scene with
    /// [`KEPT_CAPACITY`] kept ones waiting waits, for up to [`KEPT_WAIT`].
    pub fn publish(&self, scene: T) -> Result<(), T> {
        let keeps = (self.0.keeps)(&scene);
        let mut queue = self.0.lock();
        // wasm32's one thread is also the render thread: it never waits.
        if keeps && cfg!(not(target_arch = "wasm32")) {
            queue = self
                .0
                .changed
                .wait_timeout_while(queue, KEPT_WAIT, |q| !q.disconnected && q.kept() >= KEPT_CAPACITY)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        if queue.disconnected {
            return Err(scene);
        }
        // Receivers wait only on an empty queue.
        let was_empty = queue.scenes.is_empty();
        let replaced = match queue.scenes.back() {
            Some((_, false)) => queue.scenes.pop_back(),
            _ => None,
        };
        if replaced.is_some() {
            queue.dropped += 1;
            timeline::scene_dropped();
        }
        let kept = keeps && queue.kept() < KEPT_CAPACITY;
        queue.scenes.push_back((scene, kept));
        queue.published += 1;
        drop(queue);
        if was_empty {
            self.0.changed.notify_all();
        }
        // A replaced scene can own the last reference to large resources.
        // Release those references outside the queue lock.
        drop(replaced);
        Ok(())
    }

    pub fn stats(&self) -> Stats {
        self.0.stats()
    }
}

impl<T> Drop for Publisher<T> {
    fn drop(&mut self) {
        self.0.lock().disconnected = true;
        self.0.changed.notify_all();
    }
}

impl<T> Receiver<T> {
    /// Wait for a scene. Returns `None` after the producer drops and all
    /// queued scenes have been taken.
    pub fn take(&self) -> Option<T> {
        self.take_locked(self.0.lock())
    }

    fn take_locked(&self, queue: MutexGuard<'_, Queue<T>>) -> Option<T> {
        let queue = self
            .0
            .changed
            .wait_while(queue, |q| !q.disconnected && q.scenes.is_empty())
            .unwrap_or_else(|e| e.into_inner());
        self.take_front(queue)
    }

    /// Wait for a scene, the display deadline, or the producer to leave.
    pub fn take_until(&self, deadline: Instant) -> Wait<T> {
        let (queue, _) = self
            .0
            .changed
            .wait_timeout_while(
                self.0.lock(),
                deadline.saturating_duration_since(Instant::now()),
                |q| !q.disconnected && q.scenes.is_empty(),
            )
            .unwrap_or_else(|e| e.into_inner());
        if queue.scenes.is_empty() {
            return if queue.disconnected {
                Wait::Closed
            } else {
                Wait::Deadline
            };
        }
        Wait::Scene(self.take_front(queue).expect("a scene is queued"))
    }

    /// Take a waiting scene, or keep displaying the last one.
    pub fn try_take(&self) -> Option<T> {
        self.take_front(self.0.lock())
    }

    fn take_front(&self, mut queue: MutexGuard<'_, Queue<T>>) -> Option<T> {
        // Publishers wait only for a full queue, whose front is kept.
        let was_full = queue.kept() >= KEPT_CAPACITY;
        let (scene, _) = queue.scenes.pop_front()?;
        queue.taken += 1;
        drop(queue);
        if was_full {
            self.0.changed.notify_all();
        }
        Some(scene)
    }

    pub fn stats(&self) -> Stats {
        self.0.stats()
    }
}

impl<T> Drop for Receiver<T> {
    fn drop(&mut self) {
        let mut queue = self.0.lock();
        queue.disconnected = true;
        let unread = std::mem::take(&mut queue.scenes);
        drop(queue);
        self.0.changed.notify_all();
        drop(unread);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Weak, mpsc};
    use std::thread;
    use std::time::Duration;

    fn none(_: &u32) -> bool {
        false
    }

    /// Even numbers stand for frames a capture reads back.
    fn even(n: &u32) -> bool {
        n % 2 == 0
    }

    #[test]
    fn the_newest_scene_replaces_one_the_renderer_has_not_taken() {
        let (tx, rx) = channel(none);
        assert_eq!(rx.try_take(), None);
        tx.publish(1).unwrap();
        assert_eq!(rx.take(), Some(1));
        for frame in 2..=5 {
            tx.publish(frame).unwrap();
        }
        assert_eq!(tx.stats(), Stats { published: 5, taken: 1, dropped: 3, waiting: 1 });
        drop(tx);
        assert_eq!(rx.try_take(), Some(5));
        assert_eq!(rx.take(), None);
        assert_eq!(rx.stats(), Stats { published: 5, taken: 2, dropped: 3, waiting: 0 });
    }

    /// The sim publishes a thousand scenes while the renderer takes none:
    /// every publish returns at once on the publishing thread.
    #[test]
    fn the_publisher_never_waits_for_the_renderer() {
        let (tx, rx) = channel(none);
        let (done, finished) = mpsc::channel();
        let writer = thread::spawn(move || {
            for frame in 0..1000 {
                tx.publish(frame).unwrap();
            }
            done.send(tx.stats()).unwrap();
            tx
        });
        let stats = finished.recv_timeout(Duration::from_secs(5)).expect("the publisher never waits");
        assert_eq!(stats, Stats { published: 1000, taken: 0, dropped: 999, waiting: 1 });
        let _tx = writer.join().unwrap();
        assert_eq!(rx.try_take(), Some(999));
    }

    #[test]
    fn drops_reach_the_process_count_the_window_reads() {
        let before = timeline::scenes_dropped();
        let (tx, _rx) = channel(none);
        for frame in 0..4 {
            tx.publish(frame).unwrap();
        }
        // Other tests publish at the same time: the count rose by at least ours.
        assert!(timeline::scenes_dropped() >= before + 3);
    }

    #[test]
    fn a_kept_scene_is_drawn_before_the_newest_and_never_replaced() {
        let (tx, rx) = channel(even);
        for frame in [1, 2, 3, 5, 4, 7] {
            tx.publish(frame).unwrap();
        }
        assert_eq!(tx.stats(), Stats { published: 6, taken: 0, dropped: 3, waiting: 3 });
        assert_eq!(rx.try_take(), Some(2));
        assert_eq!(rx.try_take(), Some(4));
        assert_eq!(rx.try_take(), Some(7));
        assert_eq!(rx.try_take(), None);
    }

    #[test]
    fn a_kept_scene_past_the_capacity_waits_for_the_render_thread() {
        let (tx, rx) = channel(even);
        let cap = KEPT_CAPACITY as u32;
        for frame in 0..cap {
            tx.publish(frame * 2).unwrap();
        }
        let (done, published) = mpsc::channel();
        let publisher = thread::spawn(move || {
            tx.publish(cap * 2).unwrap();
            done.send(tx.stats()).unwrap();
        });
        assert!(
            published.recv_timeout(Duration::from_millis(100)).is_err(),
            "a full queue of kept scenes holds the publisher"
        );
        assert_eq!(rx.try_take(), Some(0));
        let stats = published.recv_timeout(KEPT_WAIT / 2).expect("room made");
        assert_eq!((stats.waiting, stats.dropped), (KEPT_CAPACITY, 0));
        publisher.join().unwrap();
        let taken: Vec<u32> = std::iter::from_fn(|| rx.try_take()).collect();
        assert_eq!(taken, (1..=cap).map(|f| f * 2).collect::<Vec<_>>());
    }

    #[test]
    fn a_stalled_render_thread_stops_holding_the_publisher_after_the_wait() {
        let (tx, rx) = channel(even);
        let cap = KEPT_CAPACITY as u32;
        for frame in 0..cap {
            tx.publish(frame * 2).unwrap();
        }
        let start = std::time::Instant::now();
        tx.publish(cap * 2).unwrap();
        assert!(start.elapsed() >= KEPT_WAIT);
        tx.publish(cap * 2 + 1).unwrap();
        let stats = tx.stats();
        assert_eq!((stats.waiting, stats.dropped), (KEPT_CAPACITY + 1, 1));
        drop(rx);
    }

    #[test]
    fn render_thread_exit_returns_the_scene_to_its_publisher() {
        let (tx, rx) = channel(none);
        tx.publish(1).unwrap();
        drop(rx);
        assert_eq!(tx.publish(2), Err(2));
    }

    #[test]
    fn producer_shutdown_wakes_a_reader_waiting_for_its_first_scene() {
        let (tx, rx) = channel::<u32>(none);
        let (started, ready) = mpsc::sync_channel(0);
        let (completed, done) = mpsc::channel();
        let reader = thread::spawn(move || {
            started.send(()).unwrap();
            completed.send(rx.take()).unwrap();
        });
        ready.recv().unwrap();
        drop(tx);
        assert_eq!(done.recv_timeout(Duration::from_secs(5)).unwrap(), None);
        reader.join().unwrap();
    }

    #[test]
    fn a_publish_wakes_a_reader_waiting_on_an_empty_queue() {
        let (tx, rx) = channel(none);
        let (started, ready) = mpsc::channel();
        let (completed, done) = mpsc::channel();
        let reader = thread::spawn(move || {
            // Publish can only acquire this lock once the wait releases it.
            let queue = rx.0.lock();
            started.send(()).unwrap();
            completed.send(rx.take_locked(queue)).unwrap();
        });
        ready.recv().unwrap();
        tx.publish(1).unwrap();
        assert_eq!(done.recv_timeout(Duration::from_secs(5)).expect("the reader woke"), Some(1));
        reader.join().unwrap();
    }

    /// A scene that reports, as it is destroyed, whether the queue lock
    /// was free.
    struct Probe(Weak<Shared<Probe>>, mpsc::Sender<bool>);

    impl Drop for Probe {
        fn drop(&mut self) {
            if let Some(shared) = self.0.upgrade() {
                self.1.send(shared.queue.try_lock().is_ok()).unwrap();
            }
        }
    }

    #[test]
    fn replaced_and_unread_scenes_are_destroyed_outside_the_queue_lock() {
        let (tx, rx) = channel::<Probe>(|_| false);
        let (dropped, drops) = mpsc::channel();
        let probe = || Probe(Arc::downgrade(&tx.0), dropped.clone());
        assert!(tx.publish(probe()).is_ok());
        assert!(tx.publish(probe()).is_ok());
        assert_eq!(drops.try_recv(), Ok(true), "replaced");
        drop(rx);
        assert_eq!(drops.try_recv(), Ok(true), "unread");
    }

    #[test]
    fn a_timed_take_prefers_a_queued_scene_and_distinguishes_deadline_from_close() {
        let (tx, rx) = channel(none);
        assert!(matches!(rx.take_until(Instant::now()), Wait::Deadline));
        tx.publish(1).unwrap();
        drop(tx);
        assert!(matches!(rx.take_until(Instant::now()), Wait::Scene(1)));
        assert!(matches!(rx.take_until(Instant::now()), Wait::Closed));
    }
}
