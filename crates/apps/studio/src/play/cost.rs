//! What the open level's two processes cost: the memory each holds and the
//! time each took to its first and to its whole picture
//! (docs/apps/studio/level-view.md, "What it costs"). `game.cost` and the
//! Session pane show it.
//!
//! | | Clock starts | First picture | Whole picture |
//! |---|---|---|---|
//! | Renderer | the level opened | a sketch is in the World | the game's own world is on show |
//! | Game | its process started | its first frame of the level is in hand | it has nothing left to compile |

use std::time::{Duration, Instant};

use serde_json::{Value, json};

/// How often the memory is read, at the most.
const EVERY: Duration = Duration::from_secs(1);

/// The times of one process. A time is kept until the clock starts again.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Clock {
    since: Option<Instant>,
    pub first: Option<Duration>,
    pub whole: Option<Duration>,
}

impl Clock {
    /// Starts it again when `since` is another start.
    pub fn from(&mut self, since: Option<Instant>) {
        if since.is_some() && self.since != since {
            *self = Self { since, ..Self::default() };
        }
    }

    pub fn see(&mut self, now: Instant, first: bool, whole: bool) {
        let Some(since) = self.since else { return };
        let took = now.saturating_duration_since(since);
        if first || whole {
            self.first.get_or_insert(took);
        }
        if whole {
            self.whole.get_or_insert(took);
        }
    }
}

/// One process.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Side {
    pub pid: Option<u32>,
    /// What it holds, as the system counts it (`mem_watch::footprint`).
    pub memory: Option<u64>,
    pub clock: Clock,
}

impl Side {
    pub(super) fn is(&mut self, pid: Option<u32>) {
        if self.pid != pid {
            (self.pid, self.memory) = (pid, None);
        }
    }

    fn json(&self) -> Value {
        let ms = |t: Option<Duration>| t.map(|t| t.as_millis() as u64);
        json!({
            "pid": self.pid,
            "memory": self.memory,
            "first_picture_ms": ms(self.clock.first),
            "whole_picture_ms": ms(self.clock.whole),
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cost {
    pub renderer: Side,
    pub game: Side,
    read: Option<Instant>,
}

impl Cost {
    /// The memory as it is now. Read for whoever shows it, once a second.
    pub fn read(&mut self, now: Instant) {
        if self.read.is_some_and(|at| now.saturating_duration_since(at) < EVERY) {
            return;
        }
        self.read = Some(now);
        for side in [&mut self.renderer, &mut self.game] {
            side.memory = side.pid.and_then(mem_watch::footprint);
        }
    }

    /// Both, and Studio's own memory.
    pub fn json(&self) -> Value {
        json!({
            "renderer": self.renderer.json(),
            "game": self.game.json(),
            "studio": {"pid": std::process::id(), "memory": mem_watch::footprint(std::process::id())},
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clock_keeps_its_first_times_until_it_starts_again() {
        let t0 = Instant::now();
        let at = |ms| t0 + Duration::from_millis(ms);
        let mut clock = Clock::default();
        clock.see(at(5), true, true);
        assert_eq!(clock, Clock::default(), "nothing started it");
        clock.from(Some(t0));
        clock.see(at(100), false, false);
        clock.see(at(300), true, false);
        clock.see(at(400), true, false);
        clock.see(at(900), true, true);
        clock.see(at(1500), true, true);
        assert_eq!((clock.first, clock.whole), (Some(Duration::from_millis(300)), Some(Duration::from_millis(900))));
        // The process went: its times stay, to be read.
        clock.from(None);
        assert!(clock.whole.is_some());
        clock.from(Some(at(2000)));
        assert_eq!((clock.first, clock.whole), (None, None));
        clock.see(at(2100), false, true);
        assert_eq!(clock.first, clock.whole, "a whole picture is a first one too");
    }

    #[test]
    fn a_process_that_is_gone_holds_nothing() {
        let now = Instant::now();
        let mut cost = Cost::default();
        cost.renderer.is(Some(std::process::id()));
        cost.read(now);
        assert!(cost.renderer.memory.is_none_or(|bytes| bytes > 0));
        cost.renderer.is(None);
        assert_eq!(cost.renderer.memory, None);
        assert_eq!(cost.json()["game"]["memory"], Value::Null);
        assert_eq!(cost.json()["renderer"]["first_picture_ms"], Value::Null, "no number is made up");
    }
}
