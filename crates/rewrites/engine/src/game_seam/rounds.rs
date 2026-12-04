//! Row 17 (`0x15ca10`, `post_game`) as a `World` row, with the round state
//! machine `0x15c550` it closes every round tick with (docs/rewrites/sim-world/sim-world.md,
//! "The phase stores"). The steps between the calls are `sim_game::rounds`
//! over the engine's words (`sim_game::engine`, [`super::engine`] is their
//! layout); this module is the calls, and the leaves that are Rust now.
//!
//! The row, `G` the game globals, `E` the engine globals:
//!
//! | Step | What | Calls |
//! |---|---|---|
//! | 1 | no engine in the table, or `E+0xc` is 4 (a client): return | |
//! | 2 | `E+0x1128` clear: the round countdown, by the state `(i16) G+0x6c` | the state change `15fe50` (`State::set_next`) or, for the last round, `15ba00` (`over::State::finish_last`): Rust |
//! | 2c | then the round state machine | see below |
//! | 3 | `E+0x1128` set: once (`G+0xc08` clear, then set) the game ends | `a7810(4)`: Rust (`leaves::entity_queue`) |
//! | 3a | state 1 and `G+0xc04` 1: the final results | `15b330`, `15b3a0(0)` |
//! | 3b | state 1 and `G+0xc04` not 1 (then or still) | the round state machine |
//! | 3c | then the finish `15dd10` (Rust: `State::bank_scores`, `leaves::bank_scores`), a `0x22`-byte request on the frame (`eax`), `ecx` 0 | `19eb90` |
//! | 3d | the results shown: the results block's first byte (`162030`, `Env::results_block`) cleared; the sound held quiet around two calls | `15c6f0`, `196430`, `196390` |
//!
//! The round state machine: `G+0xc04` is not the state `(i16) G+0x6c`:
//!
//! | Arm | What | Calls |
//! |---|---|---|
//! | 3 | the round number rises; the countdown is a second | `a7810(8)`: Rust |
//! | 2 | the results block's first byte cleared; a host with the results up holds the sound quiet; the countdown is five seconds | |
//! | 1 | the round resets; the results block's first byte is set; the round began now; a host gives every player its seat and its unit its flag | `157ae0`; the player walk (`19f240`) and `b58c0` are Rust |
//! | all | the engine's state virtual (`[[engine] + 0x90]`, the next state), then the state is stored and the game object flagged | the virtual; `b58c0(object, 2)` is Rust |
//!
//! The virtual pops its arguments. The frames are the guest's: the row's
//! `0x30` bytes under the driver's, the round state machine's `0x20` under
//! that. The calls' registers are as the guest leaves them for its callees.
//!
//! The guest's frame is read and written in two places
//! ([`Callouts::frame`]) beside the leaves: the end's request block and the
//! results block's first byte (a flag of the results' sound), which no store
//! holds. The player walk is over the players store: a listed player's seat
//! (`+0x1ac`) and flag bit 3 (`+2`) are its record's.

use guest_layout::entry::{EntryError, GuestCall};
use guest_layout::memory::MemFault;
use sim_game::rounds::{self, Change, Plan, Round};
use sim_game::rows as steps;
use sim_players::PlayersState;
use sim_world::{Access, StoreId, StoreSet, Tick};

use super::leaves;
use super::rows::callee;
use crate::sim_tick::{Callee, Callouts, GUEST_RESERVE, RowFuture, WorldRow};

/// The row's guest entry.
pub const ENTRY: u32 = 0x0015_ca10;
/// The round state machine's guest entry, which the row now runs.
pub const ROUND_STATE: u32 = 0x0015_c550;

const GAME: StoreSet = StoreSet::of(&[StoreId::Game]);

macro_rules! leaf {
    ($name:ident, $entry:expr, $label:expr) => {
        pub const $name: Callee = callee($entry, $label, GAME, GAME);
    };
}

leaf!(SCORE, 0x0015_b330, "final_score");
leaf!(SCORED, 0x0015_b3a0, "final_scored");
leaf!(REQUEST, 0x0019_eb90, "results_request");
leaf!(QUIET_A, 0x0015_c6f0, "quiet_a");
leaf!(QUIET_B, 0x0019_6430, "quiet_b");
leaf!(LOUD, 0x0019_6390, "loud");
/// The round reset frees every object (`159e20` -> `b8460`), and `bee60` ends their effects
/// and deletes their lights in the guest's arrays.
pub const ROUND_RESET: Callee = callee(
    0x0015_7ae0,
    "round_reset",
    StoreSet::of(&[StoreId::Game, StoreId::Objects, StoreId::Effects, StoreId::Lights]),
    StoreSet::of(&[StoreId::Game, StoreId::Objects, StoreId::Effects, StoreId::Lights]),
);

/// The engine's state virtual: the game type's round logic. Its entry is
/// not a function: the target is the engine's table's, read at the call.
pub const STATE_VIRTUAL: Callee = callee(
    0,
    "engine_state_virtual",
    StoreSet::of(&[StoreId::Game, StoreId::Players, StoreId::Objects]),
    StoreSet::of(&[StoreId::Game, StoreId::Objects]),
);

/// Every fixed function the row calls.
pub const GUEST_CALLS: &[u32] = &[
    SCORE.entry,
    SCORED.entry,
    REQUEST.entry,
    QUIET_A.entry,
    QUIET_B.entry,
    LOUD.entry,
    ROUND_RESET.entry,
];

/// Row 17.
pub const POST_GAME: WorldRow = WorldRow {
    body: post_game_body,
    callees: &[
        SCORE,
        SCORED,
        REQUEST,
        QUIET_A,
        QUIET_B,
        LOUD,
        ROUND_RESET,
        STATE_VIRTUAL,
    ],
};

/// The row's frame under the driver's: `sub esp, 0x24`, `esi`, `ebx` and the
/// return address's slot.
const POST_FRAME: u32 = 0x30;
/// The round state machine's frame under the row's: the return address,
/// `0x10` of locals, `edi`, `ebx`, `esi`.
const ROUND_FRAME: u32 = 0x20;
/// The request's place above the bottom of the row's frame: `esp + 8` after
/// both pushes, `0x24` under the return address's slot.
const REQUEST_AT: u32 = 8;

/// A call from the row's body: its frame under the driver's, `esi` the game
/// globals.
fn row_call(c: &Callouts<'_>, callee: &Callee, g: u32) -> GuestCall {
    c.guest_call(callee).reserve(crate::sim_tick::below(POST_FRAME)).esi(g)
}

/// A call from the round state machine: both frames, `edi` and `esi` the game
/// globals, `ebx` as the caller leaves it (`None`: as found).
fn round_call(entry: u32, g: u32, ebx: Option<u32>) -> GuestCall {
    let call = GuestCall::new(entry).reserve(crate::sim_tick::below(POST_FRAME).wrapping_add(ROUND_FRAME)).edi(g).esi(g);
    match ebx {
        Some(b) => call.ebx(b),
        None => call,
    }
}

fn post_game_body<'a>(a: &'a mut Access<'_>, _: &'a Tick, c: &'a Callouts<'a>) -> RowFuture<'a> {
    Box::pin(async move {
        match steps::post_plan(a) {
            Plan::Idle => Ok(()),
            Plan::Round => round(a, c).await,
            Plan::Over => over(a, c).await,
        }
    })
}

/// Step 2: the countdown and its decision, then the round state machine.
async fn round(a: &mut Access<'_>, c: &Callouts<'_>) -> Result<(), EntryError> {
    match steps::engine_write(a, |s, _| s.count_down()) {
        Round::Change { edx, or } => {
            steps::engine_write(a, |s, e| s.set_next(e, edx));
            if or {
                steps::engine_write(a, |s, _| s.mark_ranked());
            }
        }
        Round::Last => steps::last_round(a),
        Round::Tick => {}
    }
    round_state(a, c, None).await
}

/// Step 3: the game's end, once.
async fn over(a: &mut Access<'_>, c: &Callouts<'_>) -> Result<(), EntryError> {
    if steps::engine_read(a, |s, _| s.ended != 0) {
        return Ok(());
    }
    let g = game(a);
    steps::engine_write(a, |s, _| s.ended = 1);
    game_end(a, c, 4)?;
    if steps::engine_read(a, |s, _| s.state) == 1 {
        let mut closing = steps::engine_read(a, |s, _| s.next != 1);
        if !closing {
            let score = c.call(a, &SCORE, row_call(c, &SCORE, g).ebx(1)).await?.eax;
            c.call(a, &SCORED, row_call(c, &SCORED, g).ebx(score).args([0])).await?;
            closing = steps::engine_read(a, |s, _| s.next != 1);
        }
        if closing {
            round_state(a, c, Some(1)).await?;
        }
    }
    // `0x15dd10`: the scores are banked, the game marked ranked.
    if let Some(banked) = steps::finish_scores(a) {
        c.frame(|m| leaves::bank_scores(m, &banked))?;
    }
    // The request is an argument block in the row's frame.
    let at = c.record().wrapping_sub(POST_FRAME).wrapping_add(REQUEST_AT);
    c.frame(|m| -> Result<(), MemFault> {
        for (offset, value) in rounds::REQUEST_WORDS {
            m.set_u32(at.wrapping_add(offset), value)?;
        }
        m.set_u16(at.wrapping_add(rounds::REQUEST_HALF), 0xffff)
    })?;
    c.call(a, &REQUEST, row_call(c, &REQUEST, g).ebx(1).eax(at).ecx(0)).await?;
    if steps::engine_read(a, |_, e| e.shown()) {
        mark(a, c, 0)?;
        steps::engine_write(a, |s, _| s.quiet = 0);
        c.call(a, &QUIET_A, row_call(c, &QUIET_A, g).ebx(1)).await?;
        c.call(a, &QUIET_B, row_call(c, &QUIET_B, g).ebx(1)).await?;
        steps::engine_write(a, |s, _| s.quiet = 1);
        c.call(a, &LOUD, row_call(c, &LOUD, g).ebx(1)).await?;
    }
    Ok(())
}

/// The game globals' address.
fn game(a: &mut Access<'_>) -> u32 {
    steps::engine_read(a, |_, e| e.game)
}

/// The byte the results' block starts with, set to `to` when an engine
/// plays (`0x162030` names the block, `Env::results_block`): a flag of the
/// results' sound, in memory no store holds.
fn mark(a: &mut Access<'_>, c: &Callouts<'_>, to: u8) -> Result<(), EntryError> {
    if let Some(p) = steps::engine_read(a, |_, e| e.results_block()) {
        c.frame(|m| m.set_u8(p, to))?;
    }
    Ok(())
}

/// The round state machine, `0x15c550`. `ebx` is what the caller leaves it.
async fn round_state(a: &mut Access<'_>, c: &Callouts<'_>, ebx: Option<u32>) -> Result<(), EntryError> {
    let Change::To(next) = steps::engine_read(a, |s, _| s.change()) else {
        return Ok(());
    };
    let g = game(a);
    match next {
        3 => {
            steps::engine_write(a, |s, _| s.next_round());
            game_end(a, c, 8)?;
            steps::engine_write(a, |s, e| s.one_second(e));
        }
        2 => {
            mark(a, c, 0)?;
            steps::engine_write(a, |s, e| s.five_seconds(e));
        }
        1 => {
            c.call(a, &ROUND_RESET, round_call(ROUND_RESET.entry, g, ebx)).await?;
            mark(a, c, 1)?;
            steps::engine_write(a, |s, e| s.began(e));
            if !steps::engine_read(a, |_, e| e.client) {
                players(a, c)?;
            }
        }
        _ => {}
    }
    // Step 3: the engine's state virtual, told the next state.
    let (this, vtable, target, arg) = steps::engine_read(a, |s, e| (e.engine, e.vtable, e.state_virtual, s.next));
    if this == 0 || target == 0 {
        panic!("game_seam::rounds: the round moves to state {next} and the engine {this:#x} has no state virtual (table {vtable:#x})");
    }
    c.call(a, &STATE_VIRTUAL, round_call(target, g, ebx).ecx(this).edx(vtable).eax(arg).args([arg])).await?;
    // Step 4: the new state stored, the game object told.
    steps::engine_write(a, |s, _| s.settle());
    let (engine, object) = steps::engine_read(a, |s, e| (e.engine, s.object));
    if engine != 0 && object != u32::MAX {
        c.frame(|m| leaves::entity_queue(m, object, 2))?;
    }
    Ok(())
}

/// `0xa7810 (flags)`, `ret 4`: with an engine playing and a game object
/// (`G+0x24`), the object's entity is told `flags`.
fn game_end(a: &mut Access<'_>, c: &Callouts<'_>, flags: u32) -> Result<(), EntryError> {
    let (engine, object) = steps::engine_read(a, |s, e| (e.engine, s.object));
    if engine != 0 && object != u32::MAX {
        c.frame(|m| leaves::entity_queue(m, object, flags))?;
    }
    Ok(())
}

/// The seat a player's datum holds (`+0x1ac`, a half-word).
const PLAYER_SEAT: usize = 0x1ac;
/// A player's flag byte (`+2`); bit 3 is set when the round resets.
const PLAYER_FLAGS: usize = 2;

/// Arm 1's player walk, the player iterator `0x19f240` over the players
/// store (the listed players, in slot order): every player of a host gets
/// its seat and bit 3 of its flag byte, and its unit is told `0x20`.
fn players(a: &mut Access<'_>, c: &Callouts<'_>) -> Result<(), EntryError> {
    let (seat, unit_of, has_engine) = steps::engine_read(a, |s, e| (if e.seat == 0 { u32::MAX } else { e.seat }, s.units, e.engine != 0));
    let walked: Vec<usize> = {
        let pool = &mut a.write(StoreId::Players).get_mut::<PlayersState>().players;
        let listed: Vec<_> = pool.iter().filter(|(_, p)| p.listed()).map(|(h, _)| h).collect();
        for &h in &listed {
            let p = pool.get_mut(h).expect("a listed player is live");
            p.set_u16(PLAYER_SEAT, seat as u16);
            p.set_u8(PLAYER_FLAGS, p.u8_at(PLAYER_FLAGS) | 8);
        }
        listed.iter().map(|h| usize::from(h.index())).collect()
    };
    if !has_engine {
        return Ok(());
    }
    for index in walked {
        let Some(&unit) = unit_of.get(index) else {
            panic!("game_seam::rounds: the walk names player {index}, past the {} unit slots", unit_of.len());
        };
        if unit != u32::MAX {
            c.frame(|m| leaves::entity_queue(m, unit, 0x20))?;
        }
    }
    Ok(())
}
