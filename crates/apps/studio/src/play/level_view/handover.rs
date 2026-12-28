//! When the World changes from the renderer's picture to the picture of the
//! game at rest (docs/apps/studio/level-view.md, "The handover"). The game
//! draws its first frames of a level while the programs of its sky and its
//! objects still compile, so those frames lack them: the picture on show
//! stays until the game has nothing left to compile.

use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::super::Play;
use super::super::link::Purpose;
use super::super::warm::PlayState;
use crate::app::App;

/// How often the game is asked, and after how long it is asked again with
/// no answer.
const ASK: Duration = Duration::from_millis(250);
const ASK_AGAIN: Duration = Duration::from_secs(3);
/// How long the game has had nothing to compile: what one frame asks for is
/// drawn by a later one.
const CLEAR: Duration = Duration::from_millis(500);
/// The longest the change waits.
const LIMIT: Duration = Duration::from_secs(20);
/// The compile jobs the game's frames wait for (`host.memory`'s probe).
const JOBS: &str = "gfx.pipeline_draw_jobs";

/// The change to the picture of the game on this level.
#[derive(Debug, Default, PartialEq)]
pub struct Handover {
    /// The game's picture may show from now on.
    done: bool,
    /// When its first frame of the level was in hand.
    since: Option<Instant>,
    asked: Option<Instant>,
    answered: bool,
    clear: Option<Instant>,
}

impl Handover {
    /// The game's picture is whole.
    pub(in crate::play) fn is_done(&self) -> bool {
        self.done
    }

    /// The game's first frame of the level is in hand. Returns whether to
    /// ask it for its jobs.
    fn step(&mut self, now: Instant) -> bool {
        let since = *self.since.get_or_insert(now);
        self.done |= now.saturating_duration_since(since) >= LIMIT;
        let wait = if self.answered { ASK } else { ASK_AGAIN };
        let ask = !self.done && self.asked.is_none_or(|at| now.saturating_duration_since(at) >= wait);
        if ask {
            (self.asked, self.answered) = (Some(now), false);
        }
        ask
    }

    /// The game answered with `jobs` waiting.
    fn answer(&mut self, jobs: u64, now: Instant) {
        self.answered = true;
        if jobs > 0 {
            self.clear = None;
            return;
        }
        let clear = *self.clear.get_or_insert(now);
        self.done |= now.saturating_duration_since(clear) >= CLEAR;
    }
}

impl Play {
    /// The renderer shows the level at rest, and the game can say when its
    /// own picture is whole.
    fn renderer_stands_in(&self, app: &App) -> bool {
        app.pairing.held
            && app.pairing.play_state == PlayState::Idle
            && app.pairing.level_view.shows(app.session.world_rev())
            && self.has_method(agent_proto::method::HOST_MEMORY)
    }

    /// Whether the renderer's picture stays in the World though the game has
    /// one of the level.
    pub(crate) fn keeps_renderer(&self, app: &App) -> bool {
        // A run of the simulation is the renderer's to draw: the game at
        // rest has none of it.
        if self.upkeep.renderer_stays() || app.run_takes_the_world() || app.areas.rendered.needs_drawing() {
            return app.pairing.level_view.shows(app.session.world_rev());
        }
        !self.handover.done && self.renderer_stands_in(app)
    }

    /// Once a frame.
    pub(super) fn drive_handover(&mut self, app: &App, now: Instant) {
        if self.world_cut.waiting() {
            self.handover = Handover::default();
        }
        if self.handover.done || self.upkeep.renderer_stays() || !self.picture_shown(app) {
            return;
        }
        if !self.renderer_stands_in(app) {
            // The game's picture is on show already: it stays.
            self.handover.done = true;
        } else if self.handover.step(now) {
            self.call(agent_proto::method::HOST_MEMORY, json!({}), Purpose::Handover);
        }
    }

    pub(in crate::play) fn handover_answer(&mut self, result: Result<Value, agent_proto::RpcError>) {
        match result {
            // A probe that is not listed has counted nothing.
            Ok(memory) => self.handover.answer(memory["probes"][JOBS].as_u64().unwrap_or(0), Instant::now()),
            Err(_) => self.handover.done = true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The game's picture shows once it has had nothing to compile for a
    /// while, or when the wait is over.
    #[test]
    fn the_games_picture_waits_for_its_programs() {
        let t0 = Instant::now();
        let at = |ms| t0 + Duration::from_millis(ms);
        let mut h = Handover::default();
        assert!(h.step(at(0)));
        assert!(!h.step(at(300)), "one question at a time");
        h.answer(12, at(310));
        assert!(h.step(at(320)));
        h.answer(0, at(330));
        assert!(!h.done, "one frame's programs may be in and the next one's not asked for");
        assert!(h.step(at(900)));
        h.answer(3, at(910));
        assert!(h.step(at(1200)));
        h.answer(0, at(1210));
        assert!(h.step(at(1800)));
        h.answer(0, at(1810));
        assert!(h.done && !h.step(at(3000)));

        let mut slow = Handover::default();
        assert!(slow.step(at(0)));
        assert!(!slow.step(at(2000)));
        assert!(slow.step(at(3100)), "a lost answer is asked for again");
        assert!(!slow.step(at(20_000)) && slow.done);
    }
}
