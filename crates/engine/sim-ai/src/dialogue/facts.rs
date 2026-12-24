//! The facts the dialogue's eligibility and group searches read of the AI and the game, one function
//! each, typed over the AI's stores and the guest's tables, with no guest call but the engine's own
//! allegiance test that `20f040` makes in a multiplayer game.
//!
//! | Address | Port | What it answers |
//! |---|---|---|
//! | `277790` | [`actor_is_leader`] | whether the other actor's kind is the one the first's kind row names at `+6` |
//! | `272ab0` | [`actor_get_attitude`] | the stance word of the actor's style, 0 for an actor with none |
//! | `203330` | [`squad_get_orders`] | the address of the scenario's squad entry of a squad, 0 for none |
//! | `20f1a0` | [`queue_weight`] | the weight of a vocalization a unit's side already has queued |

use sim_world::Handle;

use crate::cx::AiCx;
use crate::l2;
use crate::x;

const NONE: u32 = u32::MAX;

/// `[0x471088]`: one pointer to a row a kind (an actor's `+4`) names; the row's word at `+6` is
/// [`actor_is_leader`]'s. Retail indexes it without a bound.
const KIND_ROWS: u32 = 0x0047_1088;
const KIND_ROW_LEADER: u32 = 0x6;

/// `[0x4e0350]`: the scenario; its squad block's address is at `+0x244`, `0x7c` bytes an entry.
const SCENARIO: u32 = 0x004e_0350;
const SCENARIO_SQUADS: u32 = 0x244;
const SCENARIO_SQUAD_BYTES: u32 = 0x7c;

/// `[0x4e034c]`: the globals tag. Its AI block (`+0xc8` the count, `+0xcc` the address) has one
/// element whose `+0x64` is the dialogue tag (`adlg`) the AI speaks by.
const GLOBALS: u32 = 0x004e_034c;
const GLOBALS_AI_COUNT: u32 = 0xc8;
const GLOBALS_AI_ADDRESS: u32 = 0xcc;
const AI_DIALOGUE_TAG: u32 = 0x64;
/// The dialogue definition's vocalizations block address (`+4`), `0x60` bytes an element, whose
/// `+0x24` is the pre-vocalization delay in seconds (`tag-defs-data/defs/adlg.txt`).
const DIALOGUE_VOCALIZATIONS: u32 = 0x4;
const VOCALIZATION_BYTES: u32 = 0x60;
const VOCALIZATION_DELAY: u32 = 0x24;

/// The unit's team word, in its body (`20f040` tells it).
const UNIT_TEAM: u32 = 0x138;

/// `[0x45dbc0]`, `1.0`: the weight of a vocalization nothing is queued against.
pub const OPEN_WEIGHT: f32 = 1.0;
/// `[0x45dbbc]`, `0.5`: the weight of one whose last queued entry before the deadline is the
/// unit's own.
pub const QUEUED_WEIGHT: f32 = 0.5;

/// `277790` (`edx` an actor, `ecx` another; `al`): whether the other actor's kind word (`+4`) is
/// the word `+6` of the row the table at `[0x471088]` names for the first actor's kind. The
/// callers pass the unit's actor (`[unit + 0x12c]`) first.
pub(super) fn actor_is_leader(cx: &mut AiCx<'_>, actor: u32, other: u32) -> bool {
    let kind = cx.actor(Handle::from_raw(actor)).o4();
    let row = cx.mem_u32(KIND_ROWS.wrapping_add((i32::from(kind) as u32).wrapping_mul(4)));
    let leader = cx.mem_i16(row.wrapping_add(KIND_ROW_LEADER));
    leader == cx.actor(Handle::from_raw(other)).o4()
}

/// `272ab0` (`ecx` an actor; `ax`): the word `+0x24` of the style the actor acts by (`272a00`), 0
/// when it has none.
pub(super) fn actor_get_attitude(cx: &mut AiCx<'_>, actor: u32) -> i16 {
    match x::ai::actor_get_style(cx, Handle::from_raw(actor)) {
        Some((_, attitude)) => attitude as i16,
        None => 0,
    }
}

/// `203330` (`eax` a squad; the entry in `eax`): the address of the scenario's squad entry the
/// squad's `+0x2a` names, `[[0x4e0350] + 0x244] + index * 0x7c`, or 0 for the index -1. `squad` is
/// the squad's handle (the caller of retail turns it into the squad's address); the entry's
/// words, its flags at `+0x24` among them, are the guest's.
pub(super) fn squad_get_orders(cx: &mut AiCx<'_>, squad: u32) -> u32 {
    let index = l2::squad(cx.ai, squad).scenario_squad();
    if index == -1 {
        return 0;
    }
    let scenario = cx.mem_u32(SCENARIO);
    let entries = cx.mem_u32(scenario.wrapping_add(SCENARIO_SQUADS));
    entries.wrapping_add((i32::from(index) as u32).wrapping_mul(SCENARIO_SQUAD_BYTES))
}

/// `20f1a0` (`ebx` a unit, stack 0 a vocalization's index in the dialogue's block; `ret 4`, the
/// weight in `xmm0`): what the unit's queue (`Ai::dialogue`'s list, of `Ai::vocalisations`) says of saying the
/// vocalization.
///
/// With no globals tag, no AI block, no dialogue tag or no definition the weight is
/// [`OPEN_WEIGHT`]. Else the unit's team picks the queue (`20f040`), the vocalization's delay (seconds,
/// at the game's tick rate, rounded as `fistp` rounds) added to the game tick is the deadline, and
/// the queue's entries, in time order, are walked while they are due by it: the last of them is the
/// one that matters, and the weight is [`QUEUED_WEIGHT`] when it is the unit's own, else
/// [`OPEN_WEIGHT`].
///
/// Async because `20f040` asks the engine in a multiplayer game.
pub(super) async fn queue_weight(cx: &mut AiCx<'_>, unit: u32, vocalization: u32) -> f32 {
    let globals = cx.mem_u32(GLOBALS);
    if globals == 0 {
        return OPEN_WEIGHT;
    }
    if cx.mem_u32(globals.wrapping_add(GLOBALS_AI_COUNT)) as i32 <= 0 {
        return OPEN_WEIGHT;
    }
    let ai = cx.mem_u32(globals.wrapping_add(GLOBALS_AI_ADDRESS));
    let tag = cx.mem_u32(ai.wrapping_add(AI_DIALOGUE_TAG));
    if tag == NONE {
        return OPEN_WEIGHT;
    }
    let definition = super::definition(cx, tag);
    if definition == 0 {
        return OPEN_WEIGHT;
    }

    // The team word goes to `20f040` as `eax`, zero extended.
    let team = u32::from(l2::body_u16(cx, unit, UNIT_TEAM));
    let queue = u32::from(x::game::dialogue_team_get(cx, team).await);

    let vocalizations = cx.mem_u32(definition.wrapping_add(DIALOGUE_VOCALIZATIONS));
    let element = (i32::from(vocalization as u16 as i16) as u32).wrapping_mul(VOCALIZATION_BYTES);
    let delay = f32::from_bits(cx.mem_u32(vocalizations.wrapping_add(element).wrapping_add(VOCALIZATION_DELAY)));
    let deadline = (cx.tick.tick as i32).wrapping_add(l2::ticks(cx, delay));

    // The queue's list of vocalisations, in the order of the tick each is queued for.
    let first = cx.ai.dialogue.head(queue as usize);
    let (mut last, mut next) = (NONE, first);
    while next != NONE {
        let v = crate::slot!(cx.ai, vocalisations, next);
        if v.scheduled_tick() > deadline {
            break;
        }
        last = next;
        next = v.next();
    }
    if last != NONE && crate::slot!(cx.ai, vocalisations, last).speaker() == unit {
        return QUEUED_WEIGHT;
    }
    OPEN_WEIGHT
}

#[cfg(test)]
mod tests;
