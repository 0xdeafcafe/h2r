//! Tick rows 7, 17, 19, 20, 21, 22 and 23 as `World` rows (docs/engine/sim-world-design.md,
//! "End-state rows"): `stats_update`, `post_game`, `state_4f55ec_update`,
//! `game_over_check`, `script_globals_step`, `game_save_policy` and
//! `time_clock_13c680`. Each is a function over the game store behind an
//! [`Access`]; none reads guest memory.
//!
//! What the rows read from stores the world does not hold yet (the engine's
//! globals, the players' globals, the tag table the timed block names, the
//! image's constants) is [`Env`]: derived state, not saved and not hashed,
//! which the engine's seam imports (`engine::game_seam`). The tick length is
//! the driver's `Tick::dt`.
//!
//! Two rows ask for a guest call in the middle of the row: the AI's notice
//! after a fired timer and the end fade. This module holds the steps between
//! the calls; the rows' bodies, which make the calls as the driver's
//! callouts (`engine::sim_tick::Callouts`), are `engine::game_seam::rows`.

use rules::Limits;
use sim_world::{Access, StoreId, Tick, kind};

use crate::over::{CheckInputs, FadeInputs};
use crate::results::Standings;
use crate::save_policy::{Begin, Inputs as SaveClock};
use crate::timers::Notice;
use crate::{GameState, GameStore, clock, engine, lock};

/// The records a row changed since the guest's copy was written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Dirty {
    pub timers: bool,
    pub over: bool,
    pub clock: bool,
    /// The words of the game globals ([`engine::State`]).
    pub engine: bool,
    /// The post-game results block.
    pub results: bool,
    /// The save request's words and the save module's cell.
    pub save: bool,
}

impl Dirty {
    /// Every record: what a decoded section is, for the guest's copy is
    /// not yet written from it.
    pub const ALL: Self = Self { timers: true, over: true, clock: true, engine: true, results: true, save: true };

    pub const fn any(self) -> bool {
        self.timers || self.over || self.clock || self.engine || self.results || self.save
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
    /// The timers' table (`[0x4f55ec]`), where the AI's notice finds a
    /// timer's address.
    pub timer_table: u32,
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

/// Row 19 (`0x1df500`), the start: the tick is noted.
pub fn timers_begin(a: &mut Access<'_>, t: &Tick) {
    with(a, |g| g.time = crate::time::Clock::of(t));
}

/// Row 19: timer `*next` ticks and `*next` moves on. `None` past the last
/// timer; else the AI's notice the timer's fire asks for (itself `None` when
/// the timer did not fire). The count is read at each step: the body calls
/// the AI between steps.
pub fn timer_step(a: &mut Access<'_>, next: &mut usize) -> Option<Option<Notice>> {
    with(a, |g| {
        if *next >= g.timers.timers.len() {
            return None;
        }
        let notice = g.timers.tick(*next);
        g.dirty.timers = true;
        *next += 1;
        Some(notice)
    })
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

/// Row 21 (`0x138eb0`): the after-game countdown falls. True when the end
/// fade is due: the body calls it, then [`end_fade_done`].
pub fn game_over_fade(a: &mut Access<'_>, t: &Tick) -> bool {
    with(a, |g| {
        g.time = crate::time::Clock::of(t);
        if g.over.finished == 0 || g.over.after <= 0 {
            return false;
        }
        let i = if g.over.faded == 0 {
            FadeInputs { tick_length: t.dt, fade_at: g.env.fade_at }
        } else {
            FadeInputs::default()
        };
        let due = g.over.fade(&i);
        g.dirty.over = true;
        due
    })
}

/// Row 21: the end fade ran; the row records that it did.
pub fn end_fade_done(a: &mut Access<'_>) {
    with(a, |g| {
        g.over.fade_done();
        g.dirty.over = true;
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

/// The engine's inputs a row needs once it has planned to run; absent ones
/// are a gap, named.
fn engine_env(g: &GameState, row: &'static str) -> engine::Env {
    g.inputs.engine.unwrap_or_else(|| panic!("row {row}: the engine's inputs are not imported"))
}

/// The engine's words and what the rows read around them.
pub fn engine_read<R>(a: &mut Access<'_>, f: impl FnOnce(&engine::State, &engine::Env) -> R) -> R {
    let row = a.row();
    with(a, |g| f(&g.engine, &engine_env(g, row)))
}

/// The engine's words, for a row that may change them: they are dirty after
/// a change.
pub fn engine_write<R>(a: &mut Access<'_>, f: impl FnOnce(&mut engine::State, &engine::Env) -> R) -> R {
    let row = a.row();
    with(a, |g| {
        let e = engine_env(g, row);
        let before = g.engine.clone();
        let out = f(&mut g.engine, &e);
        if g.engine != before {
            g.dirty.engine = true;
        }
        out
    })
}

/// Row 17, the last round's end (`0x15ba00`): on a machine that is not a
/// client, the game is over and its after-game countdown starts
/// ([`crate::over::State::finish_last`]).
pub fn last_round(a: &mut Access<'_>) {
    let row = a.row();
    with(a, |g| {
        let e = engine_env(g, row);
        if e.client {
            return;
        }
        let before = g.over.clone();
        g.over.finish_last(e.rate, f32::from_bits(e.end_scale));
        if g.over != before {
            g.dirty.over = true;
        }
    });
}

/// What the game's finish (`0x15dd10`) leaves to the guest's results block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Banked {
    /// The results block (`G+0x304`), whose players' and teams' totals the
    /// guest's bytes hold.
    pub block: u32,
    /// The game is over: the players' words stay.
    pub finished: bool,
    /// The team words handed over ([`engine::State::bank_scores`]).
    pub teams: [i16; Limits::RETAIL.teams],
}

/// Row 17, the game's finish (`0x15dd10`): with an engine playing, the
/// scores are banked (the teams' words here, the block's totals for the
/// caller, from the returned [`Banked`]); the game is marked ranked either
/// way.
pub fn finish_scores(a: &mut Access<'_>) -> Option<Banked> {
    let row = a.row();
    with(a, |g| {
        let e = engine_env(g, row);
        let finished = g.over.finished != 0;
        let banked = e.results_block().map(|block| Banked { block, finished, teams: g.engine.bank_scores(finished) });
        g.engine.mark_ranked();
        g.dirty.engine = true;
        banked
    })
}

/// The row's plan (row 17), from the engine's inputs and the end flag.
pub fn post_plan(a: &mut Access<'_>) -> crate::rounds::Plan {
    with(a, |g| crate::rounds::plan(g))
}

/// Row 6 (`0x15c150`): the retail engine in play, as its engine index, or
/// none. A game plays on the script index (`script`), whose engine object
/// holds none of a retail engine's rules, or on no engine at all (the
/// campaign: the table's entry is 0). Any other index with an engine
/// behind it is a game the rules host never moved onto the script index,
/// which the row names and stops on instead of running retail's rules.
pub fn retail_engine(a: &mut Access<'_>, script: u32) -> Option<u32> {
    with(a, |g| {
        let env = g.inputs.engine?;
        (env.engine != 0 && g.engine.index != script).then_some(g.engine.index)
    })
}

/// Row 7 (`0x195ed0`): the results are shown and their inputs are there.
pub fn results_shown(a: &mut Access<'_>) -> bool {
    with(a, |g| g.inputs.engine.is_some_and(|e| e.shown()) && g.inputs.results.is_some())
}

/// Row 7, step 2: the first time, the block opens. Returns the machine row
/// that opens it, when the block was not yet open; the row then reads the
/// clock and calls [`results_opened`].
pub fn results_open(a: &mut Access<'_>) -> Option<Option<usize>> {
    with(a, |g| {
        if g.results.opened != 0 {
            return None;
        }
        g.dirty.results = true;
        Some(g.results.begin_open())
    })
}

/// Row 7, step 2: the clock read `now`.
pub fn results_opened(a: &mut Access<'_>, now: u32, row: Option<usize>) {
    with(a, |g| {
        g.results.finish_open(now, row);
        g.dirty.results = true;
    });
}

/// Row 7, steps 3 and 4: the teams that play and the live players are
/// copied in. True when the game is ranked: the standings are asked for.
pub fn results_teams(a: &mut Access<'_>) -> bool {
    let row = a.row();
    with(a, |g| {
        let e = engine_env(g, row);
        let mut inputs = g
            .inputs
            .results
            .clone()
            .unwrap_or_else(|| panic!("row {row}: the results' inputs are not imported"))
            .inputs;
        inputs.teams_present = g.engine.teams_present(&e);
        g.results.teams_and_players(&inputs);
        g.dirty.results = true;
        g.engine.flags & 0x20 != 0
    })
}

/// Row 7, step 5: the standings the engine's `0x23f3e0` ranked.
pub fn results_standings(a: &mut Access<'_>, s: &Standings) {
    let row = a.row();
    with(a, |g| {
        let e = engine_env(g, row);
        let scores = g.engine.team_scores(&e);
        g.results.standings(s, &scores);
        g.dirty.results = true;
    });
}

/// Row 7, steps 6 and 7: the machines, then their links. The session is
/// read only when some machine row is in use.
pub fn results_machines(a: &mut Access<'_>) {
    let row = a.row();
    with(a, |g| {
        let r = g
            .inputs
            .results
            .clone()
            .unwrap_or_else(|| panic!("row {row}: the results' inputs are not imported"));
        g.results.machines(&r.inputs);
        let net = if g.results.machines.iter().any(|m| m.used != 0) { r.net } else { Default::default() };
        g.results.links(&net);
        g.dirty.results = true;
    });
}

/// Row 22, the start: what the request does this tick, with the clock it
/// read. `None` when the clock and flags are not imported.
pub fn save_begin(a: &mut Access<'_>) -> Option<(Begin, SaveClock)> {
    with(a, |g| {
        let env = g.inputs.save?;
        let before = g.save_policy;
        // The game-over byte and the clock are read only where the request
        // needs them.
        let over = if g.save_policy.needs_over(env.loading) { env.over } else { false };
        let clock = if env.loading || g.save_policy.kind <= 0 { SaveClock::default() } else { env.clock };
        let begin = g.save_policy.begin(env.loading, over, &clock);
        if g.save_policy != before {
            g.dirty.save = true;
        }
        Some((begin, clock))
    })
}

/// Row 22, a check's first step: the save module's cell is read, the
/// blocker cleared. True when the last save was too recent: the check is
/// unsafe at once.
pub fn save_check(a: &mut Access<'_>, clock: &SaveClock) -> bool {
    with(a, |g| {
        if let Some(cell) = g.inputs.save.and_then(|s| s.cell) {
            g.save_policy.last_save = cell;
        }
        g.dirty.save = true;
        g.save_policy.start_check(clock)
    })
}

/// Row 22: the AI named an actor that blocks the save.
pub fn save_blocked_by(a: &mut Access<'_>, id: u32) {
    with(a, |g| {
        g.save_policy.blocked_by(id);
        g.dirty.save = true;
    });
}

/// Row 22: whether the players' flag or the game's end blocks the queries
/// after the players'.
pub fn save_players_blocked(a: &mut Access<'_>) -> bool {
    with(a, |g| g.inputs.save.is_some_and(|s| s.players_blocked || s.over))
}

/// Row 22, a check's end. True when the save is due now.
pub fn save_finish_check(a: &mut Access<'_>, passed: bool, clock: &SaveClock) -> bool {
    with(a, |g| {
        g.dirty.save = true;
        g.save_policy.finish_check(passed, clock)
    })
}

/// Row 22, the save's first step: the request is spent.
pub fn save_take(a: &mut Access<'_>) {
    with(a, |g| {
        g.save_policy.take();
        g.dirty.save = true;
    });
}

/// Row 22, the save's last step: the checkpoint is stamped with this tick
/// (the clock as the guest left it after the save).
pub fn save_saved(a: &mut Access<'_>) {
    with(a, |g| {
        let clock = g.inputs.save.map(|s| s.clock).unwrap_or_default();
        g.save_policy.saved(&clock);
        g.dirty.save = true;
    });
}

/// Row 22: the request's words are for the guest before the next call.
pub fn save_dirty(a: &mut Access<'_>) {
    with(a, |g| g.dirty.save = true);
}

#[cfg(test)]
mod tests;
