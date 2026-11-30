//! Row 22 (`0x226050`, `game_save_policy`) as a `World` row
//! (docs/rewrites/sim-world/sim-world.md, "Store slots"). The policy is
//! `sim_game::save_policy::State` and its steps are `sim_game::rows::save_*`
//! ([`super::save`] is the layout); this module is the calls:
//!
//! | Step | What | Calls |
//! |---|---|---|
//! | 1 | a load-time request (`4`) saves unless the game is over | the save module `12b790` |
//! | 2 | a request of 3 or more saves at once | the top-up, the save module |
//! | 3 | a request of 1 or 2 waits `wait` ticks, then checks | the AI's blocker `1ca2d0`, three guest safety queries; the other five are Rust ([`super::queries`], and the effects query) |
//! | 4 | the third safe check in a row saves | as step 2 |
//!
//! The save module (`0x12b790`) is retail's checkpoint: it reads every
//! store, so its callee reads them all, and it stamps the tick in the
//! cell `[[0x51ebf8]]`, which is the store's `last_save` (the hash and
//! save cutover replaces it with `World::save`). The guest safety queries
//! write the blocker word they are told, which is the store's `blocker`; the
//! four that walk only the objects and players are Rust ([`super::queries`])
//! and set it themselves. The effects query `0x1778d0` takes no blocker and
//! is no callee: `sim_effects::safety::effect_near_unit` answers it over the
//! effects and objects stores and the players' units. The
//! shield top-up of every live player's unit (`0x2262d0`) is
//! [`save::top_up`], made in the guest's memory before the save: the
//! players' units are the objects' (not yet the World's).

use ::sim_effects::{rows as effects, safety};
use guest_layout::entry::EntryError;
use guest_layout::memory::MemFault;
use sim_game::rows as steps;
use sim_game::save_policy::Begin;
use sim_players::PlayersState;
use sim_world::{Access, StoreId, StoreSet, Tick};

use super::queries;
use super::rows::callee;
use super::save;
use crate::sim_tick::{Callee, Callouts, GUEST_RESERVE, RowFuture, WorldRow};

const GAME: StoreSet = StoreSet::of(&[StoreId::Game]);

/// The save module: retail's checkpoint, which reads every store a seam carries.
pub const SAVE_CALL: Callee = callee(save::SAVE, "save", crate::sim_tick::EVERY, GAME);
/// The AI's blocker: the actor that blocks a save, `-1` for none.
pub const AI_BLOCKER: Callee = callee(save::AI_BLOCKER, "ai_blocker", StoreSet::of(&[StoreId::Ai]), StoreSet::EMPTY);

/// The safety queries that are still guest calls, with their index in
/// `save::QUERIES` (the call order). Each writes the blocker it is told. The
/// others are Rust: 0, 1, 3 and 5 are [`super::queries`], 2 is
/// [`effects_unsafe`].
pub const GUEST_QUERIES: [(usize, Callee); 3] = [
    (4, callee(save::QUERIES[4], "safe_players", StoreSet::of(&[StoreId::Players]), GAME)),
    (6, callee(save::QUERIES[6], "safe_after_players", StoreSet::of(&[StoreId::Objects]), GAME)),
    (7, callee(save::QUERIES[7], "safe_after_players_2", StoreSet::of(&[StoreId::Objects]), GAME)),
];

/// Every function the row calls.
pub const GUEST_CALLS: &[u32] = &[
    save::SAVE,
    save::AI_BLOCKER,
    save::QUERIES[4],
    save::QUERIES[6],
    save::QUERIES[7],
];

/// Row 22.
pub const SAVE: WorldRow = WorldRow {
    body: save_body,
    callees: &[
        SAVE_CALL,
        AI_BLOCKER,
        GUEST_QUERIES[0].1,
        GUEST_QUERIES[1].1,
        GUEST_QUERIES[2].1,
    ],
};

fn save_body<'a>(a: &'a mut Access<'_>, _: &'a Tick, c: &'a Callouts<'a>) -> RowFuture<'a> {
    Box::pin(async move {
        let Some((begin, clock)) = steps::save_begin(a) else {
            return Ok(());
        };
        match begin {
            Begin::Done => {}
            Begin::LoadTimeSave => {
                c.call(a, &SAVE_CALL, c.guest_call(&SAVE_CALL)).await?;
            }
            Begin::Save => save(a, c).await?,
            Begin::Check => {
                let soon = steps::save_check(a, &clock);
                let passed = !soon && safe(a, c).await?;
                if steps::save_finish_check(a, passed, &clock) {
                    save(a, c).await?;
                }
            }
        }
        Ok(())
    })
}

/// The save: the request is spent, the players are topped up, the save
/// module takes the checkpoint, and its cell is stamped with this tick.
async fn save(a: &mut Access<'_>, c: &Callouts<'_>) -> Result<(), EntryError> {
    steps::save_take(a);
    c.frame(|m| save::top_up(m))?;
    c.call(a, &SAVE_CALL, c.guest_call(&SAVE_CALL).reserve(crate::sim_tick::below(save::FRAME))).await?;
    steps::save_saved(a);
    Ok(())
}

/// `0x226190`, after its first step: the AI, then the eight queries, each
/// told the blocker's address (the effects query, in third place, is Rust
/// and told nothing). `false` is unsafe.
async fn safe(a: &mut Access<'_>, c: &Callouts<'_>) -> Result<bool, EntryError> {
    let below = crate::sim_tick::below(save::SAFETY_FRAME);
    let actor = c.call(a, &AI_BLOCKER, c.guest_call(&AI_BLOCKER).reserve(below).args([0])).await?.eax;
    if actor != u32::MAX {
        // The AI's actor names itself: its `+0x18` is the blocker. The
        // actor rows are the AI's, read in the guest until its slice.
        let id = c.frame(|m| -> Result<u32, MemFault> {
            let rows = m.u32(m.u32(save::ACTORS)?.wrapping_add(0x44))?;
            m.u32((actor & 0xffff).wrapping_mul(0x888).wrapping_add(rows).wrapping_add(0x18))
        })?;
        steps::save_blocked_by(a, id);
        return Ok(false);
    }
    for n in 0..save::QUERIES.len() {
        if n == 6 && steps::save_players_blocked(a) {
            return Ok(false);
        }
        // A query that is Rust sets the blocker itself, as the callee
        // would have through the pointer it was told.
        if n == save::EFFECTS_QUERY {
            if effects_unsafe(a, c)? {
                return Ok(false);
            }
            continue;
        }
        if let Some(found) = queries::answer(a, n) {
            let Some(id) = found else { continue };
            steps::save_blocked_by(a, id);
            return Ok(false);
        }
        let (_, query) = GUEST_QUERIES.iter().find(|(i, _)| *i == n).unwrap_or_else(|| panic!("game_seam::policy: safety query {n} is neither Rust nor a callee"));
        if c.call(a, query, c.guest_call(query).reserve(below).args([save::BLOCKER])).await?.eax & 0xff != 0 {
            return Ok(false);
        }
    }
    Ok(true)
}

/// `0x1778d0`, the effects query: whether a running effect with a reach has
/// a location within it of a player's unit. `sim_effects::safety` over the
/// effects and objects stores and the players' units, in the players' slot
/// order; the tag data and the locations are the guest's memory.
fn effects_unsafe(a: &Access<'_>, c: &Callouts<'_>) -> Result<bool, EntryError> {
    let units: Vec<u32> = a.read(StoreId::Players).get::<PlayersState>().players.iter().map(|(_, p)| p.unit()).collect();
    c.frame(|m| effects::read(a, |table| effects::with_objects(a, |objects| safety::effect_near_unit(table, &units, objects, &*m))))
}
