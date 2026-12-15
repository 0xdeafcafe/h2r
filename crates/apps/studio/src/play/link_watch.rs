//! The link's timeout rule (docs/apps/studio/game-view.md, "A slow game is
//! waited for").
//!
//! A slow answer is not a lost game. One call that times out fails alone
//! (`link::CALL_TIMEOUT`); a map reload's timeout reconnects to check the
//! map's identity. While Studio reconnects, a game that answers anything on
//! the new link (its status, a refusal while it loads) is **waiting**, not
//! lost: the World says so and resumes by itself when the load ends. Only a
//! game that has answered nothing for [`GIVE_UP`] (no socket, no reply) is
//! given up.

use std::time::{Duration, Instant};

/// The link's counters, `game.status`' `live.link`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Counts {
    /// When the link last answered anything (an event that is not a loss).
    pub answered: Option<Instant>,
    /// Times the link broke and was reconnected for.
    pub reconnects: u64,
    /// Times a reconnect found the game answering and busy: waited for.
    pub waits: u64,
    /// Times a reconnect was given up ([`gives_up`]).
    pub given_up: u64,
    /// Times a dead picture was opened again while the link was up.
    pub picture_reopens: u64,
}

/// How long a link that answers nothing is retried before it is given up.
pub const GIVE_UP: Duration = super::recovery::RECONNECT_FOR;

/// Whether a reconnect begun at `since` is given up at `now`, when the game
/// last answered at `answered`: no answer for [`GIVE_UP`] since the later of
/// the two.
pub fn gives_up(since: Instant, answered: Option<Instant>, now: Instant) -> bool {
    let last = answered.map_or(since, |a| a.max(since));
    now.saturating_duration_since(last) >= GIVE_UP
}

/// Whether the game has answered on the link opened since `since` (a
/// reconnect's start): it is up and busy, so the link waits.
pub fn waiting(since: Instant, answered: Option<Instant>) -> bool {
    answered.is_some_and(|a| a > since)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_game_that_never_answers_is_given_up_after_the_limit() {
        let t0 = Instant::now();
        assert!(!gives_up(t0, None, t0 + GIVE_UP - Duration::from_millis(1)));
        assert!(gives_up(t0, None, t0 + GIVE_UP));
        assert!(!waiting(t0, None));
    }

    #[test]
    fn a_game_that_answers_while_it_loads_is_waited_for_however_long() {
        let t0 = Instant::now();
        // A two-minute level load: the new link's status answers every poll.
        let mut answered = None;
        for s in 1..=120 {
            let now = t0 + Duration::from_secs(s);
            answered = Some(now);
            assert!(waiting(t0, answered));
            assert!(!gives_up(t0, answered, now), "given up at {s} s while answering");
        }
        // Then it goes quiet: the limit counts from the last answer.
        let last = answered.unwrap();
        assert!(!gives_up(t0, answered, last + GIVE_UP - Duration::from_millis(1)));
        assert!(gives_up(t0, answered, last + GIVE_UP));
    }

    #[test]
    fn an_answer_from_before_the_drop_is_not_waiting() {
        let before = Instant::now();
        let t0 = before + Duration::from_secs(1);
        assert!(!waiting(t0, Some(before)));
        assert!(gives_up(t0, Some(before), t0 + GIVE_UP));
    }
}
