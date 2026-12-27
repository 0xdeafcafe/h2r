//! What the game says of the script it plays: its `rules.state`
//! (docs/extensions/agent/agent-api-modes.md, "Rules scripts"), asked for
//! while the game type screen's Game pane is in view and after a reload.

use std::time::{Duration, Instant};

use agent_proto::rules::State;

/// How long an answer stands before the next is asked for.
pub const EVERY: Duration = Duration::from_secs(1);

/// The paired game's last word on its script.
#[derive(Clone, Debug, Default)]
pub struct Said {
    state: Option<State>,
    /// Why the last call had no answer.
    why: Option<String>,
    /// Somebody wants to read it.
    wanted: bool,
    asked: Option<Instant>,
    waiting: bool,
}

impl Said {
    /// Ask the game when next it can be: the newest answer is read with
    /// [`Self::state`] meanwhile.
    pub fn want(&mut self) {
        self.wanted = true;
    }

    /// Whether to ask now. Taken: the caller asks.
    pub fn take_due(&mut self, now: Instant) -> bool {
        let rested = self.asked.is_none_or(|at| now.saturating_duration_since(at) >= EVERY);
        if !self.wanted || self.waiting || !rested {
            return false;
        }
        (self.wanted, self.waiting, self.asked) = (false, true, Some(now));
        true
    }

    pub fn heard(&mut self, answer: Result<State, String>) {
        self.waiting = false;
        match answer {
            Ok(state) => (self.state, self.why) = (Some(state), None),
            Err(why) => (self.state, self.why) = (None, Some(why)),
        }
    }

    /// No game is on the line.
    pub fn gone(&mut self) {
        *self = Self::default();
    }

    pub fn state(&self) -> Option<&State> {
        self.state.as_ref()
    }

    pub fn why(&self) -> Option<&str> {
        self.why.as_deref()
    }

    /// The answer stands no longer: the script it was of was replaced.
    pub fn stale(&mut self) {
        self.asked = None;
        self.wanted = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_game_is_asked_once_a_second_while_somebody_reads() {
        let mut said = Said::default();
        let start = Instant::now();
        assert!(!said.take_due(start), "nobody reads it");
        said.want();
        assert!(said.take_due(start));
        said.want();
        assert!(!said.take_due(start + 2 * EVERY), "one call at a time");
        said.heard(Ok(State { running: true, ..State::default() }));
        assert!(said.state().is_some_and(|s| s.running));
        assert!(!said.take_due(start + EVERY / 2));
        assert!(said.take_due(start + EVERY));
        said.heard(Err("no".into()));
        assert!(said.state().is_none() && said.why() == Some("no"));
        assert!(!said.take_due(start + 4 * EVERY), "nobody read it since");
        said.stale();
        assert!(said.take_due(start + EVERY));
        said.gone();
        assert!(said.why().is_none());
    }
}
