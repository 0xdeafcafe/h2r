//! Tick row 17 (`0x15ca10`, `post_game`) and the round state machine under
//! it (`0x15c550`): the steps between the guest calls the rows make, over
//! [`engine::State`] and [`engine::Env`] (docs/rewrites/sim-world/sim-world.md, "The
//! game store"). `G` is the game globals, `E` the engine globals, `T` the
//! game time:
//!
//! | Step | What | Calls |
//! |---|---|---|
//! | plan | no engine or a client: nothing; the game over (`E+0x1128`): the end; else the round | |
//! | round | states 2 and 3 count `G+0xc00` down; at 0, state 3 changes state (`edx` 1, `[G] \|= 0x20`), state 2 changes (`edx` 3) or, from round `0x1f`, ends the last round | the state change `15fe50` ([`State::set_next`]) or the last round `15ba00` ([`crate::over::State::finish_last`]), both here |
//! | change | `G+0xc04` is not the state `(i16) G+0x6c`: the arm for the new state, then the engine's state virtual, then the state is stored | the arm's calls, the virtual |
//! | over | once: `G+0xc08` set; the game ends; the final results; the request; the results sound | the end's calls |
//!
//! The row bodies make the calls (`engine::game_seam::rows`); this module
//! holds what they do to the record between them.

use rules::Limits;

use crate::GameState;
use crate::engine::{Env, State};

/// The round after which state 2 ends the last round instead of changing.
pub const LAST_ROUND: i16 = 0x1f;
/// `E+0xc`'s value on a client.
pub const CLIENT: u8 = 4;
/// The state virtual's slot in the engine's table.
pub const STATE_VIRTUAL: u32 = 0x90;

/// What row 17 does this tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plan {
    /// No game, no engine, or a client.
    Idle,
    /// The round countdown.
    Round,
    /// The game is over.
    Over,
}

/// Step 1: the row's plan from the engine's inputs and `E+0x1128`.
pub fn plan(g: &GameState) -> Plan {
    match g.inputs.engine {
        None => Plan::Idle,
        Some(e) if e.engine == 0 || e.client => Plan::Idle,
        Some(_) if g.over.finished != 0 => Plan::Over,
        Some(_) => Plan::Round,
    }
}

/// Step 2's decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Round {
    /// `15fe50` with `edx`; `or` marks `[G] |= 0x20` after it.
    Change { edx: u32, or: bool },
    /// The last round's call.
    Last,
    /// Only the closing call.
    Tick,
}

/// What the round state machine does with `G+0xc04`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// The state stays: nothing.
    None,
    /// The arm for this state, then the virtual and the store.
    To(u32),
}

impl State {
    /// Step 2: the countdown falls for states 2 and 3, and the decision at 0.
    pub fn count_down(&mut self) -> Round {
        if self.state != 2 && self.state != 3 {
            return Round::Tick;
        }
        self.countdown = self.countdown.wrapping_sub(1);
        if self.countdown as i32 > 0 {
            return Round::Tick;
        }
        match self.state {
            3 => Round::Change { edx: 1, or: true },
            _ if self.round < LAST_ROUND => Round::Change { edx: 3, or: false },
            _ => Round::Last,
        }
    }

    /// `0x15fe50`: a machine that is not a client moves the round to `to`
    /// (`G+0xc04`).
    pub fn set_next(&mut self, e: &Env, to: u32) {
        if !e.client {
            self.next = to;
        }
    }

    /// `0x1e97b0`'s teams: each team with a score word set hands it over (the
    /// caller adds it to the team's total in the guest's results block,
    /// which no store holds) and, while the game is not over, the word is
    /// cleared. Returns the words handed over, 0 for a team with none.
    pub fn bank_scores(&mut self, finished: bool) -> [i16; Limits::RETAIL.teams] {
        let mut taken = [0; Limits::RETAIL.teams];
        for (score, taken) in self.scores.iter_mut().zip(&mut taken) {
            if *score == 0 {
                continue;
            }
            *taken = *score;
            if !finished {
                *score = 0;
            }
        }
        taken
    }

    /// After state 3's change: the game's flags are marked.
    pub fn mark_ranked(&mut self) {
        self.flags |= 0x20;
    }

    /// The round state machine, step 1: `G+0xc04` against the state, the
    /// state as a sign-extended word.
    pub fn change(&self) -> Change {
        let state = self.state as i32 as u32;
        if self.next == state { Change::None } else { Change::To(self.next) }
    }

    /// Arm 3, before its call: the round number rises.
    pub fn next_round(&mut self) {
        self.round = self.round.wrapping_add(1);
    }

    /// Arm 3, after its call: the countdown is one second of ticks.
    pub fn one_second(&mut self, e: &Env) {
        self.countdown = e.rate as i32 as u32;
    }

    /// Arm 2, after its calls: a host with the results up holds the sound
    /// quiet, and the countdown is five seconds of ticks.
    pub fn five_seconds(&mut self, e: &Env) {
        if !e.client && e.show {
            self.quiet = 1;
        }
        self.countdown = (e.rate as i32 as u32).wrapping_mul(5);
    }

    /// Arm 1, after its calls: the round began at the game's tick.
    pub fn began(&mut self, e: &Env) {
        self.played = e.now;
    }

    /// Step 4: the new state is stored.
    pub fn settle(&mut self) {
        self.state = self.next as u16 as i16;
    }
}

/// The request step 3c of the over arm builds (`0x22` bytes) as `(offset,
/// word)` pairs, then a half-word of `0xffff` at [`REQUEST_HALF`].
pub const REQUEST_WORDS: [(u32, u32); 8] =
    [(0, 0), (4, 0x13), (8, !0), (0xc, !0), (0x10, !0), (0x14, !0), (0x18, !0), (0x1c, 0)];
/// The request's half-word.
pub const REQUEST_HALF: u32 = 0x20;

#[cfg(test)]
mod tests;
