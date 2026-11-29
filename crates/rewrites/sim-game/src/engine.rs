//! The game engine's globals the tick's rows read and write (tick row 6's
//! engine and the rows after it; docs/engine/sim-world.md, "The game
//! store"): `G` is the game globals `[0x4e9ae8]`, `E` the engine globals
//! `[0x4e6948]`. Neither is a contiguous record this store owns whole (`G`
//! is the game's, a few thousand bytes of which a handful of words are the
//! rounds' state), so [`State`] is the named words of `G` as a typed record
//! with `Record` write and read, in the order of its fields, and [`Env`] is
//! what the rows read from `E`, the engine table and the game time:
//! derived, neither saved nor hashed.
//!
//! The retail layout appears only at the engine's seam
//! (`engine::game_seam::engine`); this module reads no guest memory.

use sim_world::{Reader, Record, RestoreError, Writer};

/// Players a game holds (the unit table's length).
pub const PLAYERS: usize = 16;
/// Teams a game scores.
pub const TEAMS: usize = 8;

/// The words of `G` the rounds read and write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    /// `G+0`: the game's flag bits (`0x20`: ranked).
    pub flags: u32,
    /// `G+0xe`: the teams that play, a mask.
    pub teams: u16,
    /// `G+0x24`: the game object, `-1` for none.
    pub object: u32,
    /// `G+0x2c + 4 * player`: each player's unit, `-1` for none.
    pub units: [u32; PLAYERS],
    /// `(i16) G+0x6c`: the round state (1 play, 2 and 3 between rounds).
    pub state: i16,
    /// `(i16) G+0x6e`: the round number.
    pub round: i16,
    /// `G+0x70`: the game's tick when the round began.
    pub played: u32,
    /// `(i16) G+0x304+0x1c4 + 18 * team`: each team's score.
    pub scores: [i16; TEAMS],
    /// `G+0xc00`: ticks left in the round state's countdown.
    pub countdown: u32,
    /// `G+0xc04`: the state the round is moving to.
    pub next: u32,
    /// `G+0xc08`: the game's end ran.
    pub ended: u8,
    /// `G+0xc14`: which engine plays (the engine table's index).
    pub index: u32,
    /// `0x510ca1`: the results' sound is held quiet.
    pub quiet: u8,
}

impl Default for State {
    fn default() -> Self {
        Self {
            flags: 0,
            teams: 0,
            object: u32::MAX,
            units: [u32::MAX; PLAYERS],
            state: 0,
            round: 0,
            played: 0,
            scores: [0; TEAMS],
            countdown: 0,
            next: 0,
            ended: 0,
            index: 0,
            quiet: 0,
        }
    }
}

impl Record for State {
    fn write(&self, w: &mut Writer) {
        w.u32(self.flags);
        w.u16(self.teams);
        w.u32(self.object);
        for &u in &self.units {
            w.u32(u);
        }
        w.u16(self.state as u16);
        w.u16(self.round as u16);
        w.u32(self.played);
        for &s in &self.scores {
            w.u16(s as u16);
        }
        w.u32(self.countdown);
        w.u32(self.next);
        w.u8(self.ended);
        w.u32(self.index);
        w.u8(self.quiet);
    }

    fn read(r: &mut Reader<'_>) -> Result<Self, RestoreError> {
        let mut s = Self {
            flags: r.u32()?,
            teams: r.u16()?,
            object: r.u32()?,
            ..Self::default()
        };
        for u in &mut s.units {
            *u = r.u32()?;
        }
        s.state = r.u16()? as i16;
        s.round = r.u16()? as i16;
        s.played = r.u32()?;
        for v in &mut s.scores {
            *v = r.u16()? as i16;
        }
        s.countdown = r.u32()?;
        s.next = r.u32()?;
        s.ended = r.u8()?;
        s.index = r.u32()?;
        s.quiet = r.u8()?;
        Ok(s)
    }
}

/// What the rows read from `E`, the engine table and the game time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Env {
    /// `G`: the game globals' address, the callees' `edi` and `esi`.
    pub game: u32,
    /// `E`: the engine globals' address, the callees' `ebx`.
    pub globals: u32,
    /// `E+0xc` is 4: this machine is a client.
    pub client: bool,
    /// `E+8`: the engine's mode word (the AI compares it with 1 and 2).
    pub mode: u32,
    /// `[0x55e4d0 + 4 * G+0xc14]`: the engine, 0 for none.
    pub engine: u32,
    /// `[engine]`: its virtual table, 0 for none.
    pub vtable: u32,
    /// `[vtable+0x90]`: the engine's state virtual, 0 for none.
    pub state_virtual: u32,
    /// `E+0x184` bit 0: the game has teams.
    pub teams_on: bool,
    /// `E+0x1b8`: the seat each player is given.
    pub seat: u32,
    /// `[0x510ca0]`: the results are on screen.
    pub show: bool,
    /// `[0x510cb1]`: they are held.
    pub held: bool,
    /// `(i16) [T+2]`: the game time's rate.
    pub rate: i16,
    /// `[T+8]`: the game time's tick.
    pub now: u32,
    /// `[0x45dda8]`, as bits: what the rate is multiplied by for the
    /// after-game countdown the last round's end starts (`0x1389c0`).
    pub end_scale: u32,
}

impl Env {
    /// The results phase runs: shown and not held.
    pub const fn shown(&self) -> bool {
        self.show && !self.held
    }

    /// `0x162030`: the game's results block (`G+0x304`) when an engine
    /// plays, else none.
    pub const fn results_block(&self) -> Option<u32> {
        if self.engine == 0 { None } else { Some(self.game.wrapping_add(RESULTS_BLOCK)) }
    }
}

/// `G+0x304`: the game's results block, which `0x162030` names.
pub const RESULTS_BLOCK: u32 = 0x304;

impl State {
    /// `0x161e60`: whether `team` plays.
    pub fn team_present(&self, e: &Env, team: i32) -> bool {
        if e.engine == 0 || !e.teams_on || !(0..TEAMS as i32).contains(&team) {
            return false;
        }
        u32::from(self.teams) & (1 << team) != 0
    }

    /// `0x1587f0`: `team`'s score, or -1.
    pub fn team_score(&self, e: &Env, team: i32) -> i32 {
        if !self.team_present(e, team) {
            return -1;
        }
        i32::from(self.scores[team as usize])
    }

    /// The post-game results' `teams_present` for every team slot.
    pub fn teams_present(&self, e: &Env) -> [bool; crate::results::TEAMS] {
        std::array::from_fn(|t| self.team_present(e, t as i32))
    }

    /// The score of each team slot (-1 for a team that does not play).
    pub fn team_scores(&self, e: &Env) -> [i32; crate::results::TEAMS] {
        std::array::from_fn(|t| self.team_score(e, t as i32))
    }
}

#[cfg(test)]
mod tests;
