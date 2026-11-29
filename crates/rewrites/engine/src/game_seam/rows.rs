//! Rows 19, 20, 21 and 23 as the driver's `World` rows (docs/engine/sim-world.md,
//! "World rows and callouts"). The steps are `sim_game::rows`, pure over the
//! game store; these bodies run them over the `Access` the driver builds and
//! make the two guest calls the rows still need as declared callees:
//!
//! | Row | Callee | Called |
//! |---|---|---|
//! | 19 `state_4f55ec_update` | the AI's notice `0x1c9830` ([`AI_NOTICE`]) | once per timer that fires, after that timer |
//! | 21 `script_globals_step` | the end fade `0x188cd0` ([`END_FADE`]) | once, when the countdown first reaches the fade's threshold |
//!
//! A callout's seam scatters the game store's dirty records before the call
//! (`sim_bridge::world::scatter_dirty`), so the guest sees the timers as the
//! row left them. Rows 20 and 23 call nothing.

use sim_game::rows as steps;
use sim_world::{Access, StoreId, StoreSet, Tick};

use super::timers;
use crate::sim_tick::{Callee, Callouts, RECORD_SIZE, RowFuture, WorldRow};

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
                .reserve(RECORD_SIZE.wrapping_add(timers::FRAME))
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
