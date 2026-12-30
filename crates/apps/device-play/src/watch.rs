//! What a game that runs wants of whoever sends to it, asked every second on
//! a connection of its own: whether it is played, and which map the person
//! picked. While it is asked, the game says that its maps come.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use device_link::client::Client;
use device_link::wire::Wishes;

use crate::talk::Way;

const EVERY: Duration = Duration::from_secs(1);
/// How long the game may take to say it, before it is asked anew.
const ANSWERS: Duration = Duration::from_secs(8);
/// Between two looks at whether this is over.
const STEP: Duration = Duration::from_millis(50);

pub struct Watch {
    way: Mutex<Way>,
    seen: Mutex<Wishes>,
    over: AtomicBool,
}

/// Ends the watch when it goes, however the sending ended.
pub struct Ends<'a>(&'a Watch);

impl Drop for Ends<'_> {
    fn drop(&mut self) {
        self.0.over.store(true, Ordering::Relaxed);
    }
}

impl Watch {
    /// `seen` is what the game says now.
    pub fn new(way: Way, seen: Wishes) -> Self {
        Self {
            way: Mutex::new(way),
            seen: Mutex::new(seen),
            over: AtomicBool::new(false),
        }
    }

    pub fn ends(&self) -> Ends<'_> {
        Ends(self)
    }

    /// What it said last. A game that does not answer is as it was.
    pub fn seen(&self) -> Wishes {
        self.seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The game is reached by this one from now on.
    pub fn by(&self, way: &Way) {
        self.way
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone_from(way);
    }

    fn open(&self) -> Option<Client> {
        let way = self
            .way
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let client = way.connect().ok()?;
        client.set_timeout(Some(ANSWERS)).ok()?;
        Some(client)
    }

    /// Asks until it is over.
    pub fn looks(&self) {
        let mut client = None;
        while !self.over.load(Ordering::Relaxed) {
            if client.is_none() {
                client = self.open();
            }
            if let Some(open) = &mut client {
                match open.watch() {
                    Ok(seen) => *self.seen.lock().unwrap_or_else(PoisonError::into_inner) = seen,
                    Err(_) => client = None,
                }
            }
            for _ in 0..EVERY.as_millis() / STEP.as_millis() {
                if self.over.load(Ordering::Relaxed) {
                    return;
                }
                thread::sleep(STEP);
            }
        }
    }
}
