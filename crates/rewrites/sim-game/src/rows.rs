//! Tick rows 19, 20, 21 and 23 as `World` rows (docs/engine/sim-world-design.md,
//! "End-state rows"): `state_4f55ec_update`, `game_over_check`,
//! `script_globals_step` and `time_clock_13c680`. Each is a function over
//! the game store behind an [`Access`]; none reads guest memory.
//!
//! What the rows read from stores the world does not hold yet (the engine's
//! globals, the players' globals, the tag table the timed block names, the
//! image's constants) is [`Env`]: derived state, not saved and not hashed,
//! which the engine's seam imports (`engine::game_seam`). The tick length is
//! the driver's `Tick::dt`.
//!
//! Two rows ask for a guest call or a write into another subsystem's memory
//! in the middle of the row ([`Callout`]): a row sets [`GameState::pending`]
//! and returns; the driver [serves](GameState::serve) it, imports the store
//! again and runs the row again, which carries on from where it stopped.

use sim_world::{Access, StoreId, Tick, kind};

use crate::over::{CheckInputs, FadeInputs};
use crate::timers::Notice;
use crate::{GameState, GameStore, clock, lock};

/// What a row asks of the driver before it carries on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Callout {
    /// Row 19: tell the AI of the pair that fired (guest `0x1c9830`).
    AiNotice(Notice),
    /// Row 21: fade the sound classes for the end (`engine::game_seam::fade::end_fade`).
    EndFade,
}

/// The records a row changed since the guest's copy was written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Dirty {
    pub timers: bool,
    pub over: bool,
    pub clock: bool,
}

impl Dirty {
    pub const fn any(self) -> bool {
        self.timers || self.over || self.clock
    }
}

/// The inputs the rows read from outside the store.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Env {
    /// The timed block exists (`[0x510c50]` is not null).
    pub block: bool,
    /// The level's top (`[0x45dbc0]`), as bits.
    pub one: u32,
    /// The table's row count the timed block's slots name.
    pub row_count: i32,
    /// For each slot in range of the rows, its row's `+0x1c` and `+0x20`
    /// words as bits.
    pub rows: [(u32, u32); clock::SLOTS],
    /// Row 20's inputs; `None` on a client or a machine that is not a host
    /// or single machine, where the row does nothing. `tick_length` is
    /// filled from the tick.
    pub check: Option<CheckInputs>,
    /// Seconds left at which the end fade runs (`[0x45dc0c]`).
    pub fade_at: f32,
}

/// The game store behind `a`, for a row that writes it.
pub fn with<R>(a: &mut Access<'_>, f: impl FnOnce(&mut GameState) -> R) -> R {
    let row = a.row();
    let world = a.write(StoreId::Game);
    let store = world
        .store_mut(kind::GAME)
        .unwrap_or_else(|| panic!("row {row}: the world holds no game store"));
    let store = store
        .as_any_mut()
        .and_then(|s| s.downcast_mut::<GameStore>())
        .unwrap_or_else(|| panic!("row {row}: the game store is not a GameStore"));
    f(&mut lock(&store.0))
}

/// Row 19 (`0x1df500`): each timer in table order. A fired pair's AI notice
/// is a callout after that timer; the row resumes at the next one.
pub fn timers(a: &mut Access<'_>, t: &Tick) {
    with(a, |g| {
        g.time = crate::time::Clock::of(t);
        g.served = None;
        let mut i = g.cursor;
        loop {
            if i >= g.timers.timers.len() {
                g.cursor = 0;
                return;
            }
            let notice = g.timers.tick(i);
            g.dirty.timers = true;
            i += 1;
            if let Some(n) = notice {
                g.cursor = i;
                g.pending = Some(Callout::AiNotice(n));
                return;
            }
        }
    });
}

/// Row 20 (`0x138e40`): the game-over flag follows the players' globals.
pub fn game_over_check(a: &mut Access<'_>, t: &Tick) {
    with(a, |g| {
        g.time = crate::time::Clock::of(t);
        let Some(mut i) = g.env.check else { return };
        i.tick_length = t.dt;
        g.over.check(&i);
        g.dirty.over = true;
    });
}

/// Row 21 (`0x138eb0`): the after-game countdown falls; the end fade is a
/// callout, after which the row records that it ran.
pub fn game_over_fade(a: &mut Access<'_>, t: &Tick) {
    with(a, |g| {
        g.time = crate::time::Clock::of(t);
        if g.served.take() == Some(Callout::EndFade) {
            g.over.fade_done();
            g.dirty.over = true;
            return;
        }
        if g.over.finished == 0 || g.over.after <= 0 {
            return;
        }
        let i = if g.over.faded == 0 {
            FadeInputs { tick_length: t.dt, fade_at: g.env.fade_at }
        } else {
            FadeInputs::default()
        };
        let due = g.over.fade(&i);
        g.dirty.over = true;
        if due {
            g.pending = Some(Callout::EndFade);
        }
    });
}

/// Row 23 (`0x13c680`): the timed block steps by the tick length. A null
/// block leaves the state alone.
pub fn time_clock(a: &mut Access<'_>, t: &Tick) {
    with(a, |g| {
        g.time = crate::time::Clock::of(t);
        if !g.env.block {
            return;
        }
        let e = g.env;
        let i = clock::Inputs {
            tick_length: t.dt.to_bits(),
            one: e.one,
            row_count: e.row_count,
            rows: e.rows,
        };
        g.clock.step(&i);
        g.dirty.clock = true;
    });
}

#[cfg(test)]
mod tests;
