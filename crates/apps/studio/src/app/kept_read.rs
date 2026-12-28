//! An answer the window draws from while the next one is read on a thread:
//! what a pane shows of files, for one that takes longer than a frame.
//!
//! [`Kept::get`] is asked every frame with what the answer is of (the
//! package, and `App::packages_written` for one made from packages). While
//! that is the same, the same answer comes back. When it is another, the
//! thread reads it and the pane goes on with the one it has. An agent's call,
//! a run without a window and the browser read there and then.

use std::sync::Arc;
use std::sync::mpsc::{self, TryRecvError};

use super::App;

pub(crate) struct Kept<K, T> {
    have: Option<(K, Arc<T>)>,
    due: Option<(K, mpsc::Receiver<T>)>,
    /// The one whose thread stopped without an answer: it is not asked again.
    stopped: Option<K>,
}

impl<K, T> Default for Kept<K, T> {
    fn default() -> Self {
        Self { have: None, due: None, stopped: None }
    }
}

/// A copy of a pane's state starts with nothing: what is on its way comes to
/// the one that asked for it.
impl<K, T> Clone for Kept<K, T> {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl<K, T> std::fmt::Debug for Kept<K, T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Kept").field("has", &self.have.is_some()).field("reads", &self.due.is_some()).finish()
    }
}

impl<K: Clone + PartialEq, T: Send + 'static> Kept<K, T> {
    /// The answer for `key`, or the last one there was with what it was of,
    /// while `job` reads this one. `job` makes the read, which holds nothing
    /// of the window's. It runs here and now unless `aside`.
    pub(crate) fn get<J>(&mut self, key: &K, aside: bool, job: impl FnOnce() -> J) -> Option<(&K, &Arc<T>)>
    where
        J: FnOnce() -> T + Send + 'static,
    {
        self.take(!aside && self.due.as_ref().is_some_and(|(k, _)| k == key));
        let have = self.have.as_ref().is_some_and(|(k, _)| k == key);
        if !have && !aside {
            self.due = None;
            self.have = Some((key.clone(), Arc::new(job()())));
        } else if !have && self.due.is_none() && self.stopped.as_ref() != Some(key) {
            self.start(key, job());
        }
        self.have.as_ref().map(|(k, t)| (k, t))
    }

    /// The last answer there was with what it is of, without a look at
    /// whether the next one is in.
    pub(crate) fn last(&self) -> Option<(&K, &Arc<T>)> {
        self.have.as_ref().map(|(k, t)| (k, t))
    }

    /// Whether there is an answer to go on with, of whatever it is.
    pub(crate) fn has(&self) -> bool {
        self.have.is_some()
    }

    /// Takes in what the thread has read, for whoever counts the reads.
    pub(crate) fn settle(&mut self) {
        self.take(false);
    }

    /// Whether one is being read.
    pub(crate) fn reads(&self) -> bool {
        self.due.is_some()
    }

    /// Whether the read of `key` stopped without an answer.
    pub(crate) fn stopped(&self, key: &K) -> bool {
        self.stopped.as_ref() == Some(key)
    }

    /// Takes what the thread has read; `wait` for it.
    fn take(&mut self, wait: bool) {
        let Some((key, rx)) = &self.due else { return };
        let got = if wait { rx.recv().map_err(|_| TryRecvError::Disconnected) } else { rx.try_recv() };
        match got {
            Ok(t) => self.have = Some((key.clone(), Arc::new(t))),
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => self.stopped = Some(key.clone()),
        }
        self.due = None;
    }

    #[cfg(feature = "native")]
    fn start(&mut self, key: &K, job: impl FnOnce() -> T + Send + 'static) {
        let (tx, rx) = mpsc::channel();
        let being_read = super::being_read::BeingRead::begin();
        let run = move || {
            let _being_read = being_read;
            // Nobody listens once the pane is gone.
            let _ = tx.send(job());
            super::new_map::wake();
        };
        // With no thread to be had it is asked again the next frame.
        if std::thread::Builder::new().name("studio-read".into()).spawn(run).is_ok() {
            self.due = Some((key.clone(), rx));
        }
    }

    /// The browser has no threads: nothing asks for one there.
    #[cfg(not(feature = "native"))]
    fn start(&mut self, key: &K, job: impl FnOnce() -> T + Send + 'static) {
        self.have = Some((key.clone(), Arc::new(job())));
    }
}

impl App {
    /// Whether a [`Kept`] is read on a thread now.
    pub(crate) fn reads_kept_aside(&self) -> bool {
        #[cfg(feature = "native")]
        return self.aside();
        #[cfg(not(feature = "native"))]
        false
    }
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;

    fn shown(kept: &mut Kept<u32, u32>, key: u32, aside: bool) -> Option<(u32, u32)> {
        kept.get(&key, aside, || move || key * 2).map(|(k, t)| (*k, **t))
    }

    #[test]
    fn the_last_answer_stands_until_the_next_one_is_in() {
        let mut kept = Kept::default();
        assert_eq!(shown(&mut kept, 4, false), Some((4, 8)));
        let (go, held) = mpsc::channel::<()>();
        let slow = move || move || {
            let _ = held.recv();
            10
        };
        assert_eq!(kept.get(&5, true, slow).map(|(k, t)| (*k, **t)), Some((4, 8)));
        assert_eq!(shown(&mut kept, 5, true), Some((4, 8)), "one read at a time");
        assert!(crate::app::being_read::running() > 0, "a walk waits for it");
        go.send(()).unwrap();
        // One that needs the answer waits for the read under way.
        assert_eq!(shown(&mut kept, 5, false), Some((5, 10)));
    }

    #[test]
    fn a_read_that_stops_is_not_asked_for_again() {
        let mut kept: Kept<u32, u32> = Kept::default();
        let read = |kept: &mut Kept<u32, u32>| kept.get(&1, true, || || -> u32 { panic!("a read that stops") }).is_none();
        assert!(read(&mut kept));
        for _ in 0..5000 {
            assert!(read(&mut kept));
            if kept.stopped(&1) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        panic!("the read never stopped");
    }
}
