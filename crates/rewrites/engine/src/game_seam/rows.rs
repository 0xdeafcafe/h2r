//! Rows 6, 7, 17, 19, 20, 21, 22 and 23 as the driver's `World` rows
//! (docs/engine/sim-world.md, "World rows and callouts"). The steps are
//! `sim_game::rows` and `sim_game::rounds`, pure over the game store; these
//! bodies run them over the `Access` the driver builds and make the guest
//! calls the rows still need as declared callees:
//!
//! | Row | Callees | Called |
//! |---|---|---|
//! | 6 `game_engine` | the engine's shared steps `0x15c150` ([`ENGINE_UPDATE`]) | once, on the script index or no engine; a retail engine index stops by name |
//! | 7 `stats_update` | the CRT `time`, the engine's standings `0x23f3e0` | the clock when the block opens; the standings when the game is ranked |
//! | 17 `post_game` | the round's leaves and the engine's state virtual | by the round state, see [`post_game_body`] |
//! | 19 `state_4f55ec_update` | the AI's notice `0x1c9830` ([`AI_NOTICE`]) | once per timer that fires, after that timer |
//! | 21 `script_globals_step` | the end fade `0x188cd0` ([`END_FADE`]) | once, when the countdown first reaches the fade's threshold |
//! | 22 `game_save_policy` | the AI's blocker and eight safety queries, the save module `0x12b790` ([`SAVE_CALL`]) | by the policy, see [`save_body`] |
//!
//! A callout's seam scatters the game store's dirty records before the call
//! (`sim_bridge::world::scatter_dirty`), so the guest sees the records as the
//! row left them, and imports the callee's writes after it, so the row
//! reads what the callee left. Rows 20 and 23 call nothing. What a body
//! reads in the guest's frame ([`Callouts::frame`]) is named where it does:
//! an argument block, an out-parameter, a byte a returned pointer names,
//! and the shield top-up.

use sim_game::rows as steps;
use sim_world::{Access, StoreId, StoreSet, Tick};

use super::{engine, results, timers};
use crate::sim_tick::{Callee, Callouts, GUEST_RESERVE, RowFuture, WorldRow};

pub(super) const fn callee(entry: u32, name: &'static str, reads: StoreSet, writes: StoreSet) -> Callee {
    Callee { entry, name, reads, writes }
}

/// The AI's notice of a fired pair: it reads the timer's record in the
/// guest's table and writes the AI's state.
pub const AI_NOTICE: Callee = Callee {
    entry: timers::AI_NOTICE,
    name: "ai_notice",
    reads: StoreSet::of(&[StoreId::Game]),
    writes: StoreSet::of(&[StoreId::Ai]),
};

/// The end fade: the sound classes' targets (`tick_phases::sound_classes`
/// names what it writes).
pub const END_FADE: Callee = Callee {
    entry: crate::tick_phases::sound_classes::END_FADE,
    name: "end_fade",
    reads: StoreSet::EMPTY,
    writes: StoreSet::of(&[StoreId::Sound]),
};

/// Row 19.
pub const TIMERS: WorldRow = WorldRow { body: timers_body, callees: &[AI_NOTICE] };
/// Row 20.
pub const CHECK: WorldRow = WorldRow { body: check_body, callees: &[] };
/// Row 21.
pub const FADE: WorldRow = WorldRow { body: fade_body, callees: &[END_FADE] };
/// Row 23.
pub const CLOCK: WorldRow = WorldRow { body: clock_body, callees: &[] };

fn timers_body<'a>(a: &'a mut Access<'_>, t: &'a Tick, c: &'a Callouts<'a>) -> RowFuture<'a> {
    Box::pin(async move {
        steps::timers_begin(a, t);
        let mut next = 0;
        while let Some(notice) = steps::timer_step(a, &mut next) {
            let Some(n) = notice else { continue };
            // The timer's address in the guest's table (`Env::timer_table`,
            // set at the import); no store borrow is held across the call.
            let table = steps::with(a, |g| g.env.timer_table);
            let call = c
                .guest_call(&AI_NOTICE)
                .reserve(GUEST_RESERVE.wrapping_add(timers::FRAME))
                .eax(0)
                .ecx(u32::from(n.b))
                .edx(u32::from(n.a))
                .ebx(c.record())
                .esi(timers::timer_at(table, n.timer))
                .edi(n.timer as u16 as u32)
                .args([u32::from(n.a), u32::from(n.b), 0, 0]);
            c.call(a, &AI_NOTICE, call).await?;
        }
        Ok(())
    })
}

fn check_body<'a>(a: &'a mut Access<'_>, t: &'a Tick, _: &'a Callouts<'a>) -> RowFuture<'a> {
    Box::pin(async move {
        steps::game_over_check(a, t);
        Ok(())
    })
}

fn fade_body<'a>(a: &'a mut Access<'_>, t: &'a Tick, c: &'a Callouts<'a>) -> RowFuture<'a> {
    Box::pin(async move {
        if steps::game_over_fade(a, t) {
            c.call(a, &END_FADE, c.guest_call(&END_FADE).ebx(c.record())).await?;
            steps::end_fade_done(a);
        }
        Ok(())
    })
}

fn clock_body<'a>(a: &'a mut Access<'_>, t: &'a Tick, _: &'a Callouts<'a>) -> RowFuture<'a> {
    Box::pin(async move {
        steps::time_clock(a, t);
        Ok(())
    })
}

/// The engine's shared steps: the netgame item and announcer ticks, the
/// players' trait and speed steps and the local players' fade. The game's
/// rules are not here: a game plays on the script index, whose engine
/// object holds only the shared empty bodies in the rule slots (the
/// per-player `+0x3c` and per-tick `+0x48`), and the rules host runs the
/// script. It reads the players and the objects and writes the game and the
/// extensions' state.
pub const ENGINE_UPDATE: Callee = callee(
    engine::ENTRY,
    "game_engine",
    StoreSet::of(&[StoreId::Players, StoreId::Objects]),
    StoreSet::of(&[StoreId::Game, StoreId::Ext]),
);

/// Row 6: the engine's shared steps, called once.
pub const ENGINE: WorldRow = WorldRow { body: engine_body, callees: &[ENGINE_UPDATE] };

fn engine_body<'a>(a: &'a mut Access<'_>, _: &'a Tick, c: &'a Callouts<'a>) -> RowFuture<'a> {
    Box::pin(async move {
        // No fallback to a retail engine's rules: a record the rules host
        // did not move onto the script index is a gap, named here.
        if let Some(index) = steps::retail_engine(a, engine::SCRIPT_INDEX) {
            panic!(
                "row 6 game_engine: engine index {index} is a retail engine; every multiplayer record plays on the script index {} (rules::record::move_onto_script_index)",
                engine::SCRIPT_INDEX
            );
        }
        c.call(a, &ENGINE_UPDATE, c.guest_call(&ENGINE_UPDATE).ebx(c.record())).await?;
        Ok(())
    })
}

/// The CRT `time`: the kernel's clock, which no store holds.
pub const TIME_CALL: Callee = callee(results::TIME, "crt_time", StoreSet::EMPTY, StoreSet::EMPTY);

/// The engine's standings: players and teams sorted by the engine's score,
/// written into the caller's frame.
pub const STANDINGS: Callee = callee(results::STANDINGS, "standings", StoreSet::of(&[StoreId::Game, StoreId::Players]), StoreSet::EMPTY);

/// Row 7.
pub const RESULTS: WorldRow = WorldRow { body: results_body, callees: &[TIME_CALL, STANDINGS] };

fn results_body<'a>(a: &'a mut Access<'_>, _: &'a Tick, c: &'a Callouts<'a>) -> RowFuture<'a> {
    Box::pin(async move {
        if !steps::results_shown(a) {
            return Ok(());
        }
        if let Some(row) = steps::results_open(a) {
            let call = c.guest_call(&TIME_CALL).reserve(GUEST_RESERVE.wrapping_add(results::OPEN_DEPTH)).args([0]);
            let now = c.call(a, &TIME_CALL, call).await?.eax;
            steps::results_opened(a, now, row);
        }
        if steps::results_teams(a) {
            let below = GUEST_RESERVE.wrapping_add(results::FRAME);
            let at = c.record().wrapping_sub(results::FRAME).wrapping_add(results::STANDINGS_AT);
            c.call(a, &STANDINGS, c.guest_call(&STANDINGS).reserve(below).args([1, 0]).esi(at)).await?;
            // The standings are the callee's out-block in the frame.
            let ranks = c.frame(|m| results::standings_in(m, at))?;
            steps::results_standings(a, &ranks);
        }
        steps::results_machines(a);
        Ok(())
    })
}

pub use super::policy::SAVE;
pub use super::rounds::POST_GAME;
