//! Row 17 (`0x15ca10`, `post_game`) as a `World` row, with the round state
//! machine `0x15c550` it closes every round tick with (docs/engine/sim-world.md,
//! "The game store"). The steps between the calls are `sim_game::rounds` over
//! the engine's words (`sim_game::engine`, [`super::engine`] is their
//! layout); this module is the calls.
//!
//! The row, `G` the game globals, `E` the engine globals:
//!
//! | Step | What | Calls |
//! |---|---|---|
//! | 1 | no engine in the table, or `E+0xc` is 4 (a client): return | |
//! | 2 | `E+0x1128` clear: the round countdown, by the state `(i16) G+0x6c` | `15fe50`, or `15ba00` for the last round |
//! | 2c | then the round state machine | see below |
//! | 3 | `E+0x1128` set: once (`G+0xc08` clear, then set) the game ends | `a7810(4)` |
//! | 3a | state 1 and `G+0xc04` 1: the final results | `15b330`, `15b3a0(0)` |
//! | 3b | state 1 and `G+0xc04` not 1 (then or still) | the round state machine |
//! | 3c | then a `0x22`-byte request on the frame (`eax`), `ecx` 0 | `15dd10`, `19eb90` |
//! | 3d | the results shown: the pointer `162030` names a byte, cleared; the sound held quiet around two calls | `162030`, `15c6f0`, `196430`, `196390` |
//!
//! The round state machine: `G+0xc04` is not the state `(i16) G+0x6c`:
//!
//! | Arm | What | Calls |
//! |---|---|---|
//! | 3 | the round number rises; the countdown is a second | `a7810(8)` |
//! | 2 | the pointer `162030` names a byte, cleared; a host with the results up holds the sound quiet; the countdown is five seconds | `162030` |
//! | 1 | the round resets; the pointer's byte is set; the round began now; a host gives every player its seat and its unit its flag | `157ae0`, `162030`, `19f240` per player, `b58c0` |
//! | all | the engine's state virtual (`[[engine] + 0x90]`, the next state), then the state is stored and the game object flagged | the virtual, `b58c0(object, 2)` |
//!
//! `a7810`, `b58c0` and the virtual pop their arguments. The frames are the
//! guest's: the row's `0x30` bytes under the driver's, the round state
//! machine's `0x20` under that, whose locals are the player iterator. The
//! calls' registers are as the guest leaves them for its callees.
//!
//! The guest's frame is read and written in four places
//! ([`Callouts::frame`]): the end's request block, the byte `162030` names
//! (a flag of the results' sound), the iterator, and the datum fields a
//! host gives each player (`+0x1ac` the seat, `+2` bit 3), which the next
//! `19f240` call's import carries into the players store.

use guest_layout::entry::{EntryError, GuestCall};
use guest_layout::memory::MemFault;
use sim_game::rounds::{self, Change, Plan, Round};
use sim_game::rows as steps;
use sim_world::{Access, StoreId, StoreSet, Tick};

use super::engine;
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

leaf!(STATE_CHANGE, 0x0015_fe50, "round_state_change");
leaf!(LAST, 0x0015_ba00, "last_round");
leaf!(END, 0x000a_7810, "game_end");
leaf!(SCORE, 0x0015_b330, "final_score");
leaf!(SCORED, 0x0015_b3a0, "final_scored");
leaf!(FINISH, 0x0015_dd10, "game_finish");
leaf!(REQUEST, 0x0019_eb90, "results_request");
leaf!(POINTER, 0x0016_2030, "results_flag");
leaf!(QUIET_A, 0x0015_c6f0, "quiet_a");
leaf!(QUIET_B, 0x0019_6430, "quiet_b");
leaf!(LOUD, 0x0019_6390, "loud");
leaf!(ROUND_RESET, 0x0015_7ae0, "round_reset");

/// The player iterator: reads the players, writes its frame.
pub const NEXT_PLAYER: Callee =
    callee(0x0019_f240, "next_player", StoreSet::of(&[StoreId::Players]), StoreSet::of(&[StoreId::Game, StoreId::Players]));
/// An object's flags.
pub const OBJECT_FLAGS: Callee =
    callee(0x000b_58c0, "object_flags", StoreSet::of(&[StoreId::Objects]), StoreSet::of(&[StoreId::Objects, StoreId::Game]));
/// The engine's state virtual: the game type's round logic. Its entry is
/// not a function: the target is the engine's table's, read at the call.
pub const STATE_VIRTUAL: Callee = callee(
    0,
    "engine_state_virtual",
    StoreSet::of(&[StoreId::Game, StoreId::Players, StoreId::Objects]),
    StoreSet::of(&[StoreId::Game, StoreId::Ext, StoreId::Objects]),
);

/// Every fixed function the row calls.
pub const GUEST_CALLS: &[u32] = &[
    STATE_CHANGE.entry,
    LAST.entry,
    END.entry,
    SCORE.entry,
    SCORED.entry,
    FINISH.entry,
    REQUEST.entry,
    POINTER.entry,
    QUIET_A.entry,
    QUIET_B.entry,
    LOUD.entry,
    ROUND_RESET.entry,
    NEXT_PLAYER.entry,
    OBJECT_FLAGS.entry,
];

/// Row 17.
pub const POST_GAME: WorldRow = WorldRow {
    body: post_game_body,
    callees: &[
        STATE_CHANGE,
        LAST,
        END,
        SCORE,
        SCORED,
        FINISH,
        REQUEST,
        POINTER,
        QUIET_A,
        QUIET_B,
        LOUD,
        ROUND_RESET,
        NEXT_PLAYER,
        OBJECT_FLAGS,
        STATE_VIRTUAL,
    ],
};

/// The row's frame under the driver's: `sub esp, 0x24`, `esi`, `ebx` and the
/// return address's slot.
const POST_FRAME: u32 = 0x30;
/// The round state machine's frame under the row's: the return address,
/// `0x10` of locals, `edi`, `ebx`, `esi`.
const ROUND_FRAME: u32 = 0x20;
/// The locals' base under the row's frame: the iterator.
const ITERATOR: u32 = 0x14;
/// The request's place above the bottom of the row's frame: `esp + 8` after
/// both pushes, `0x24` under the return address's slot.
const REQUEST_AT: u32 = 8;

/// A call from the row's body: its frame under the driver's, `esi` the game
/// globals.
fn row_call(c: &Callouts<'_>, callee: &Callee, g: u32) -> GuestCall {
    c.guest_call(callee).reserve(GUEST_RESERVE.wrapping_add(POST_FRAME)).esi(g)
}

/// A call from the round state machine: both frames, `edi` and `esi` the game
/// globals, `ebx` as the caller leaves it (`None`: as found).
fn round_call(entry: u32, g: u32, ebx: Option<u32>) -> GuestCall {
    let call = GuestCall::new(entry).reserve(GUEST_RESERVE.wrapping_add(POST_FRAME).wrapping_add(ROUND_FRAME)).edi(g).esi(g);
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
    let g = game(a);
    match steps::engine_write(a, |s, _| s.count_down()) {
        Round::Change { edx, or } => {
            c.call(a, &STATE_CHANGE, row_call(c, &STATE_CHANGE, g).edx(edx)).await?;
            if or {
                steps::engine_write(a, |s, _| s.mark_ranked());
            }
        }
        Round::Last => {
            c.call(a, &LAST, row_call(c, &LAST, g)).await?;
        }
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
    c.call(a, &END, row_call(c, &END, g).ebx(1).args([4])).await?;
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
    c.call(a, &FINISH, row_call(c, &FINISH, g).ebx(1)).await?;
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
        mark(a, c, || row_call(c, &POINTER, g).ebx(1), 0).await?;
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

/// `162030`, and if it answers a pointer, `162030` again and that byte set
/// to `to`: a flag of the results' sound, in memory no store holds.
async fn mark(a: &mut Access<'_>, c: &Callouts<'_>, call: impl Fn() -> GuestCall, to: u8) -> Result<(), EntryError> {
    if c.call(a, &POINTER, call()).await?.eax != 0 {
        let p = c.call(a, &POINTER, call()).await?.eax;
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
            c.call(a, &END, round_call(END.entry, g, ebx).args([8])).await?;
            steps::engine_write(a, |s, e| s.one_second(e));
        }
        2 => {
            mark(a, c, || round_call(POINTER.entry, g, ebx), 0).await?;
            steps::engine_write(a, |s, e| s.five_seconds(e));
        }
        1 => {
            c.call(a, &ROUND_RESET, round_call(ROUND_RESET.entry, g, ebx)).await?;
            mark(a, c, || round_call(POINTER.entry, g, ebx), 1).await?;
            steps::engine_write(a, |s, e| s.began(e));
            if !steps::engine_read(a, |_, e| e.client) {
                players(a, c, g, ebx).await?;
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
        c.call(a, &OBJECT_FLAGS, round_call(OBJECT_FLAGS.entry, g, ebx).args([object, 2])).await?;
    }
    Ok(())
}

/// Arm 1's player walk: every player of a host gets its seat and its unit
/// its flag. The iterator is the frame's locals.
async fn players(a: &mut Access<'_>, c: &Callouts<'_>, g: u32, ebx: Option<u32>) -> Result<(), EntryError> {
    let e = steps::engine_read(a, |_, e| e.globals);
    let iter = c.record().wrapping_sub(POST_FRAME).wrapping_sub(ITERATOR);
    c.frame(|m| -> Result<(), MemFault> {
        let pool = m.u32(engine::PLAYERS_ARRAY)?;
        m.set_u32(iter.wrapping_add(4), pool)?;
        m.set_u32(iter.wrapping_add(8), u32::MAX)?;
        m.set_u32(iter.wrapping_add(0xc), u32::MAX)
    })?;
    let next = || round_call(NEXT_PLAYER.entry, g, ebx).ebx(e).esi(iter);
    while c.call(a, &NEXT_PLAYER, next()).await?.eax as u8 != 0 {
        let (seat, unit_of, has_engine) = steps::engine_read(a, |s, e| (if e.seat == 0 { u32::MAX } else { e.seat }, s.units, e.engine != 0));
        let (player, unit) = c.frame(|m| -> Result<(u32, Option<u32>), MemFault> {
            let index = m.u32(iter.wrapping_add(8))? as u16 as i16 as i32;
            let player = m.u32(iter)?;
            m.set_u16(player.wrapping_add(0x1ac), seat as u16)?;
            if !has_engine {
                return Ok((player, None));
            }
            let Some(&unit) = usize::try_from(index).ok().and_then(|i| unit_of.get(i)) else {
                panic!("game_seam::rounds: the iterator names player {index}, past the {} unit slots", unit_of.len());
            };
            Ok((player, (unit != u32::MAX).then_some(unit)))
        })?;
        if let Some(unit) = unit {
            let call = round_call(OBJECT_FLAGS.entry, g, None).ebx(e).esi(player).args([unit, 0x20]);
            c.call(a, &OBJECT_FLAGS, call).await?;
        }
        c.frame(|m| -> Result<(), MemFault> {
            let flags = m.u8(player.wrapping_add(2))?;
            m.set_u8(player.wrapping_add(2), flags | 8)
        })?;
    }
    Ok(())
}
