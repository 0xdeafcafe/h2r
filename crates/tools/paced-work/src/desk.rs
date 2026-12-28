//! Where threads wait for their turn.

use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::Duration;

use crate::pace::Speed;
use crate::queue::{Queue, Start, Ticket};

/// A thread that waits looks up this often for a stop.
const LOOK: Duration = Duration::from_millis(500);

/// The queue, shared by the threads that work it.
pub struct Desk {
    queue: Mutex<Queue>,
    bell: Condvar,
    clock: Box<dyn Fn() -> Duration + Send + Sync>,
    /// Told on the worker's own thread how fast the unit it starts goes.
    begins: fn(Speed),
}

impl std::fmt::Debug for Desk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Desk").field("queue", &*self.look()).finish_non_exhaustive()
    }
}

/// A unit under way. It is over when this is dropped.
pub struct Turn<'a> {
    desk: &'a Desk,
    pub ticket: Ticket,
}

impl std::fmt::Debug for Turn<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Turn").field("ticket", &self.ticket).finish_non_exhaustive()
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        let now = (self.desk.clock)();
        self.desk.with(|queue| queue.ended(self.ticket, now));
    }
}

impl Desk {
    /// `clock` never goes back. `begins` sets the calling thread's place
    /// behind or beside the rest of the machine.
    pub fn new(clock: impl Fn() -> Duration + Send + Sync + 'static, begins: fn(Speed)) -> Desk {
        Desk { queue: Mutex::default(), bell: Condvar::new(), clock: Box::new(clock), begins }
    }

    /// The queue, to read.
    pub fn look(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Changes the queue, and has whoever waits look again.
    pub fn with<T>(&self, change: impl FnOnce(&mut Queue) -> T) -> T {
        let out = change(&mut self.look());
        self.bell.notify_all();
        out
    }

    /// Changes what was asked of the queue, and decides the pace at once.
    pub fn ask<T>(&self, change: impl FnOnce(&mut Queue) -> T) -> T {
        let now = (self.clock)();
        self.with(|queue| {
            let out = change(queue);
            queue.decide(now);
            out
        })
    }

    /// How the machine is now.
    pub fn facts(&self, facts: crate::Facts) {
        let now = (self.clock)();
        self.with(|queue| queue.facts(facts, now));
    }

    /// Waits until a unit of the foremost of `tickets` may start. None when
    /// nothing is left of them, or once `stop` says so.
    pub fn turn(&self, tickets: &[Ticket], stop: &dyn Fn() -> bool) -> Option<Turn<'_>> {
        let mut queue = self.look();
        queue.asks(tickets, true);
        let got = loop {
            if stop() {
                break None;
            }
            match queue.start(tickets, (self.clock)()) {
                Start::Go(ticket, speed) => break Some((ticket, speed)),
                Start::Gone => break None,
                Start::Wait(back) => {
                    let long = back.map_or(LOOK, |back| back.clamp(Duration::from_millis(1), LOOK));
                    queue = self.bell.wait_timeout(queue, long).unwrap_or_else(|e| e.into_inner()).0;
                }
            }
        };
        queue.asks(tickets, false);
        drop(queue);
        // One that stood behind this may go now.
        self.bell.notify_all();
        let (ticket, speed) = got?;
        (self.begins)(speed);
        Some(Turn { desk: self, ticket })
    }

    /// Ends the turn of a read that goes on for many units, and waits for its
    /// next one. The read holds `held` between.
    pub fn next_turn<'a>(&'a self, held: &mut Option<Turn<'a>>, ticket: Ticket, stop: &dyn Fn() -> bool) {
        held.take();
        *held = self.turn(&[ticket], stop);
    }
}
