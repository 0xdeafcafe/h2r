//! Tick phase 22 (`0x226050`, `game_save_policy`): when to take the
//! checkpoint a save request asks for (docs/rewrites/sim-world/sim-world.md, "The game
//! store"). A request waits until the game has been safe for three checks
//! in a row, one check every `check_seconds`; a request of 3 or more saves
//! at once; a request lapses after `lapse_seconds`.
//!
//! The system is three steps the engine drives around its seams (the
//! safety queries of the other subsystems, the shield top-up, the save
//! module): [`State::begin`], then for a check [`State::start_check`],
//! the seams' answers and [`State::finish_check`], then [`State::saved`].

use sim_core::fpu::fistp_f32;
use sim_world::{Reader, Record, RestoreError, Writer};

/// The checks in a row a request needs before it saves.
pub const SAFE_CHECKS: i16 = 3;

/// The request: `0x4701ec` and the words after it, and the tick of the
/// last save (`[[0x51ebf8]]`, kept by the save module's cell).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct State {
    /// `0x4701ec`: 0 none, 1 and 2 wait for a safe moment (2 never lapses
    /// while waiting), 3 or more save at once, 4 a load-time save.
    pub kind: i32,
    /// `0x4701f0`: ticks until the next safety check.
    pub wait: i32,
    /// `0x4701f4`: the tick the request began.
    pub since: i32,
    /// `0x4701f8`: safe checks in a row.
    pub safe: u16,
    /// `0x4701fc`: the actor blocking the save, `-1` for none.
    pub blocker: u32,
    /// The tick of the last save, `-1` for never.
    pub last_save: u32,
}

impl Default for State {
    fn default() -> Self {
        Self {
            kind: 0,
            wait: 0,
            since: 0,
            safe: 0,
            blocker: 0,
            last_save: u32::MAX,
        }
    }
}

impl Record for State {
    fn write(&self, w: &mut Writer) {
        w.u32(self.kind as u32);
        w.u32(self.wait as u32);
        w.u32(self.since as u32);
        w.u16(self.safe);
        w.u32(self.blocker);
        w.u32(self.last_save);
    }

    fn read(r: &mut Reader<'_>) -> Result<Self, RestoreError> {
        Ok(Self {
            kind: r.u32()? as i32,
            wait: r.u32()? as i32,
            since: r.u32()? as i32,
            safe: r.u16()?,
            blocker: r.u32()?,
            last_save: r.u32()?,
        })
    }
}

/// What the system reads from the clock and the constants.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Inputs {
    /// `[T + 8]`: the tick count.
    pub now: i32,
    /// `(i16) [T + 2]`: ticks per second.
    pub rate: i16,
    /// `[T + 4]`: the tick's length in seconds.
    pub tick_length: f32,
    /// `[0x45e1f4]`: seconds between safety checks.
    pub check_seconds: f32,
    /// `[0x45dc18]`: seconds before a request lapses.
    pub lapse_seconds: f32,
    /// `[0x45dc00]`: seconds two saves must be apart.
    pub apart_seconds: f32,
}

/// What a tick does after the gates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Begin {
    /// Nothing more this tick.
    Done,
    /// A load-time save: take the checkpoint, nothing else.
    LoadTimeSave,
    /// Top the players up, take the checkpoint, stamp it ([`State::saved`]).
    Save,
    /// The safety check is due.
    Check,
}

impl State {
    /// Steps 1 to 4. `loading` is the world's flag at `W + 5` set;
    /// `over` is the engine's game-over byte, read only by the requests
    /// that need it (the caller passes it lazily: see `needs_over`).
    pub fn begin(&mut self, loading: bool, over: bool, inp: &Inputs) -> Begin {
        if loading {
            if self.kind != 4 {
                return Begin::Done;
            }
            self.kind = 0;
            return if over {
                Begin::Done
            } else {
                Begin::LoadTimeSave
            };
        }
        if self.kind <= 0 {
            return Begin::Done;
        }
        if self.kind >= 3 {
            if !over {
                return Begin::Save;
            }
            self.kind = 0;
            self.lapse(inp);
            return Begin::Done;
        }
        if self.wait > 0 {
            self.wait -= 1;
            self.lapse_unless_two(inp);
            return Begin::Done;
        }
        Begin::Check
    }

    /// Whether [`State::begin`] reads the game-over byte: a load-time
    /// request or one of 3 or more.
    pub fn needs_over(&self, loading: bool) -> bool {
        if loading {
            self.kind == 4
        } else {
            self.kind >= 3
        }
    }

    /// `0x226190`, its first step: the blocker is cleared, and the answer
    /// is whether the last save was too recent (`0x226270`), which makes
    /// the check unsafe at once.
    pub fn start_check(&mut self, inp: &Inputs) -> bool {
        self.blocker = u32::MAX;
        self.too_soon(inp)
    }

    /// `0x226270`: the last save is too recent.
    pub fn too_soon(&self, inp: &Inputs) -> bool {
        if self.last_save == u32::MAX {
            return false;
        }
        let apart = fistp_f32(f32::from(inp.rate) * inp.apart_seconds);
        inp.now <= (self.last_save as i32).wrapping_add(apart)
    }

    /// The AI named an actor that blocks the save: its id is kept.
    pub fn blocked_by(&mut self, actor_id: u32) {
        self.blocker = actor_id;
    }

    /// The end of a check: `safe` is whether every query passed. Returns
    /// whether to save now; otherwise the lapse test has run.
    pub fn finish_check(&mut self, safe: bool, inp: &Inputs) -> bool {
        let mut now = false;
        if safe {
            self.safe = self.safe.wrapping_add(1);
            now = (self.safe as i16) >= SAFE_CHECKS;
        } else {
            self.safe = 0;
        }
        self.wait = fistp_f32(f32::from(inp.rate) * inp.check_seconds);
        if !now {
            self.lapse_unless_two(inp);
        }
        now
    }

    /// The save's first step: the request is spent.
    pub fn take(&mut self) {
        self.kind = 0;
    }

    /// The save's last step: the checkpoint is stamped with this tick.
    pub fn saved(&mut self, inp: &Inputs) {
        self.last_save = inp.now as u32;
    }

    fn lapse_unless_two(&mut self, inp: &Inputs) {
        if self.kind != 2 {
            self.lapse(inp);
        }
    }

    /// The lapse test: `(now - since) * tick length` at or over the limit
    /// (ordered) ends the request.
    fn lapse(&mut self, inp: &Inputs) {
        let seconds = inp.now.wrapping_sub(self.since) as f32 * inp.tick_length;
        if seconds >= inp.lapse_seconds {
            self.kind = 0;
        }
    }
}

#[cfg(test)]
mod tests;
