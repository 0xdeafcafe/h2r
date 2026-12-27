//! The clock of what moves by itself in an object's picture: a glow that
//! swings, a texture that slides (docs/apps/studio/level-lights.md, "What
//! moves in it"). One for every picture, as the light they stand in is, so
//! two pictures of one thing show it at the same time.

use timeline::host_clock::Instant;

/// How many times a second a picture that moves is drawn again: once for
/// each tick of the game.
const A_SECOND: f64 = 30.0;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Clock {
    /// Where it stood when it was last stopped, set or started.
    at: f64,
    /// Since when it runs; none while it stands.
    since: Option<Instant>,
}

impl Default for Clock {
    fn default() -> Self {
        Self { at: 0.0, since: Some(Instant::now()) }
    }
}

impl Clock {
    /// The time on it, in seconds.
    pub(crate) fn now(&self) -> f64 {
        self.since.map_or(self.at, |since| self.at + (since.elapsed().as_secs_f64() * A_SECOND).floor() / A_SECOND)
    }

    /// The time a small picture that does not run shows: where it stands,
    /// or where it was started.
    pub(crate) fn held(&self) -> f64 {
        self.at
    }

    pub(crate) fn runs(&self) -> bool {
        self.since.is_some()
    }

    /// Runs it on from where it is, or stops it there.
    pub(crate) fn run(&mut self, on: bool) {
        *self = Self { at: self.now(), since: on.then(Instant::now) };
    }

    /// Stops it at `seconds`.
    pub(crate) fn stand_at(&mut self, seconds: f64) {
        *self = Self { at: if seconds.is_finite() { seconds.max(0.0) } else { 0.0 }, since: None };
    }

    /// How far it is into a `swing`. Dragged to the end of one, it is at the
    /// end and not at the start of the next.
    pub(crate) fn within(&self, swing: f64) -> f64 {
        let now = self.now();
        if !self.runs() && now <= swing { now } else { now % swing }
    }

    /// Stops it an eighth of a `swing` further on, or back.
    pub(crate) fn step(&mut self, swing: f64, back: bool) {
        let eighth = swing / 8.0;
        let at = (self.within(swing) / eighth).round() + if back { -1.0 } else { 1.0 };
        self.stand_at(at.rem_euclid(8.0) * eighth);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_runs_until_it_is_stood_somewhere() {
        let mut clock = Clock::default();
        assert!(clock.runs());
        assert_eq!(clock.held(), 0.0);
        clock.stand_at(3.5);
        assert!(!clock.runs());
        assert_eq!((clock.now(), clock.held()), (3.5, 3.5));
        clock.run(true);
        assert!(clock.runs() && clock.now() >= 3.5, "it goes on from there");
        clock.run(false);
        assert!(!clock.runs());
        for none in [-1.0, f64::NAN, f64::INFINITY] {
            clock.stand_at(none);
            assert_eq!(clock.now(), 0.0);
        }
    }

    #[test]
    fn it_is_somewhere_in_a_swing() {
        let mut clock = Clock::default();
        clock.stand_at(8.0);
        assert_eq!(clock.within(8.0), 8.0, "dragged to the end");
        clock.stand_at(19.0);
        assert_eq!(clock.within(8.0), 3.0);
    }

    #[test]
    fn eight_steps_go_round_a_swing() {
        let mut clock = Clock::default();
        clock.stand_at(0.0);
        for eighth in [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 0.0] {
            clock.step(8.0, false);
            assert_eq!(clock.now(), eighth);
        }
        clock.step(8.0, true);
        assert_eq!(clock.now(), 7.0);
    }
}
