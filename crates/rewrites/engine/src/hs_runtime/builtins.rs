//! Engine-facing HaloScript builtins with a Rust body
//! (docs/engine/hs_vm.md, "Builtins in Rust"). The VM asks
//! [`GuestEngine`]'s `call` first; an evaluator address in [`TABLE`] runs
//! here, inside the same `Cx::write` segment, with no parked pass and no
//! guest call. Every other builtin still parks and runs its lifted
//! evaluator ([`crate::hs_guest`]).
//!
//! A body gets the evaluated arguments of the call and answers the value
//! the lifted evaluator passes to its return cast `0x00209ae0`, at the
//! descriptor's return type; the VM casts it to the node's type, as the
//! guest does. A narrow return (boolean, short, enum) answers its
//! zero-extended value; the lifted evaluators leave the bytes above the
//! width as whatever their stack slot held, which nothing reads.
//!
//! Each body is checked against its lifted evaluator in
//! `sim_bridge::sim_native::hs_builtin_differential`.
//!
//! | Evaluator | Builtins | Body |
//! |---|---|---|
//! | `0x2a0d10` | `players` | [`players`] |
//! | `0x2a1010` | `list_get` | [`list_get`] |
//! | `0x2a1060` | `list_count` | [`list_count`] |
//! | `0x2a1a20` | `object_get_health`, `unit_get_health` | [`health`] |
//! | `0x2a1a90` | `object_get_shield`, `unit_get_shield` | [`shield`] |
//! | `0x2a4850` | `device_get_position` | [`device_position`] |
//! | `0x2a3ce0` | `unit_in_vehicle` | [`unit_in_vehicle`] |
//! | `0x2a8d30` | `game_difficulty_get` | [`difficulty`] |
//! | `0x2a95c0` | `structure_bsp_index` | [`bsp_index`] |
//! | `0x2a9a30` | `game_is_cooperative` | [`cooperative`] |
//! | `0x2a4e10` | `ai_get_object`, `ai_get_unit` | [`ai_unit`] |
//! | `0x2a5940` | `ai_living_count` | [`ai_living_count`] |
//! | `0x2a5a10` | `ai_strength` | [`ai_strength`] |
//! | `0x2a5ad0` | `ai_nonswarm_count` | [`ai_nonswarm_count`] |
//! | `0x2a5b30` | `ai_actors` | [`ai_actors`] |
//! | `0x2a5d70` | `ai_vehicle_get` | [`ai_vehicle`] |
//! | `0x2a5db0` | `ai_vehicle_get_from_starting_location` | [`ai_vehicle_from_start`] |
use super::ai;
use super::{
    EngineCall, GAME_GLOBALS, GuestEngine, FIRST, NODES, OBJECTS, COUNT, NODE_NEXT, NODE_OBJECT,
};
use crate::players_phases::{PLAYER_SIZE, PLAYERS, UNIT};
use guest_layout::datum::DatumArray;
use guest_layout::memory::{GuestMemory, MemFault};
use hs::vm::Cell;

/// A builtin's Rust body: memory in, the evaluator's raw value out.
pub type Body = fn(&mut dyn GuestMemory, &EngineCall<'_>) -> Result<Cell, MemFault>;

/// The evaluators with a Rust body, by their guest address.
pub const TABLE: &[(u32, &str, Body)] = &[
    (0x002a_0d10, "players", players),
    (0x002a_1010, "list_get", list_get),
    (0x002a_1060, "list_count", list_count),
    (0x002a_1a20, "object_get_health", health),
    (0x002a_1a90, "object_get_shield", shield),
    (0x002a_4850, "device_get_position", device_position),
    (0x002a_3ce0, "unit_in_vehicle", unit_in_vehicle),
    (0x002a_8d30, "game_difficulty_get", difficulty),
    (0x002a_95c0, "structure_bsp_index", bsp_index),
    (0x002a_9a30, "game_is_cooperative", cooperative),
    (0x002a_4e10, "ai_get_object", ai_unit),
    (0x002a_5940, "ai_living_count", ai_living_count),
    (0x002a_5a10, "ai_strength", ai_strength),
    (0x002a_5ad0, "ai_nonswarm_count", ai_nonswarm_count),
    (0x002a_5b30, "ai_actors", ai_actors),
    (0x002a_5d70, "ai_vehicle_get", ai_vehicle),
    (0x002a_5db0, "ai_vehicle_get_from_starting_location", ai_vehicle_from_start),
];

/// The Rust body of the builtin whose evaluator is at `evaluate`.
pub fn lookup(evaluate: u32) -> Option<Body> {
    TABLE.iter().find(|(at, ..)| *at == evaluate).map(|(.., body)| *body)
}

const NONE: u32 = u32::MAX;
/// The game globals' mode word (`1` is the campaign), the difficulty
/// short and the co-op byte.
const GAME_MODE: u32 = 8;
const GAME_DIFFICULTY: u32 = 0x132;
const GAME_COOPERATIVE: u32 = 0x134;
/// The structure BSP index (`u16`).
const BSP_INDEX: u32 = 0x0046_86c4;
/// The word an object-less health or shield query answers (`[0x45dbcc]`).
const NO_OBJECT_VALUE: u32 = 0x0045_dbcc;
/// An object body's flag byte; bit 2 answers zero for health and shield.
const BODY_FLAGS: u32 = 0x10a;
const BODY_HEALTH: u32 = 0xec;
const BODY_SHIELD: u32 = 0xf0;
/// A unit body's word naming its vehicle seat (-1 out of a vehicle).
const UNIT_SEAT: u32 = 0x1fc;
/// A device's position, in its body.
const DEVICE_POSITION: u32 = 0x140;

/// `0x0029f480` (`players`): a new object list holding the unit of every
/// player that has one, in player-table order, each at the head.
fn players(m: &mut dyn GuestMemory, _: &EngineCall<'_>) -> Result<Cell, MemFault> {
    let list = GuestEngine::new_list(m)?;
    let table = DatumArray::at(m.u32(PLAYERS)?);
    let mut at = table.next_index(m, 0)?;
    while let Some(index) = at {
        let data = m.u32(table.addr.wrapping_add(guest_layout::datum::layout::DATA))?;
        let unit = m.u32(data.wrapping_add(PLAYER_SIZE.wrapping_mul(index as u32)).wrapping_add(UNIT))?;
        if unit != NONE {
            GuestEngine::append(m, list, unit)?;
        }
        at = table.next_index(m, index + 1)?;
    }
    Ok(Cell(list))
}

/// One step of a list's node chain (`0x001dee80`): the node's object and
/// the node after it, or none for both past the end.
fn step(m: &dyn GuestMemory, node: u32) -> Result<(u32, u32), MemFault> {
    if node == NONE {
        return Ok((NONE, NONE));
    }
    let nodes = DatumArray::at(m.u32(NODES)?);
    let at = nodes.element_addr(m, (node & 0xffff) as i32)?;
    Ok((m.u32(at.wrapping_add(NODE_OBJECT))?, m.u32(at.wrapping_add(NODE_NEXT))?))
}

/// `0x002a1010` (`list_get`): the object `index` nodes into `list`; a
/// negative index is the first, one past the end answers -1.
fn list_get(m: &mut dyn GuestMemory, call: &EngineCall<'_>) -> Result<Cell, MemFault> {
    let list = call.arguments[0].0;
    let mut index = call.arguments[1].0 as u16 as i16;
    let (mut object, mut cursor) = (NONE, NONE);
    if list != NONE {
        let first = m.u32(GuestEngine::list(m, list)?.wrapping_add(FIRST))?;
        (object, cursor) = step(m, first)?;
    }
    while index > 0 && object != NONE {
        (object, cursor) = if cursor == NONE { (NONE, NONE) } else { step(m, cursor)? };
        index -= 1;
    }
    Ok(Cell(object))
}

/// `0x002a1060` (`list_count`): the objects in `list`, 0 for none.
fn list_count(m: &mut dyn GuestMemory, call: &EngineCall<'_>) -> Result<Cell, MemFault> {
    let list = call.arguments[0].0;
    if list == NONE {
        return Ok(Cell(0));
    }
    Ok(Cell(u32::from(m.u16(GuestEngine::list(m, list)?.wrapping_add(COUNT))?)))
}

/// `0x000badc0(handle, -1)`: the object's body, or 0.
fn object_body(m: &dyn GuestMemory, handle: u32) -> Result<u32, MemFault> {
    if handle == NONE {
        return Ok(0);
    }
    let array = m.u32(OBJECTS)?;
    let index = handle & 0xffff;
    if index as i32 >= m.i32(array.wrapping_add(0x38))? {
        return Ok(0);
    }
    let at = m.u32(array.wrapping_add(0x24))?.wrapping_mul(index).wrapping_add(m.u32(array.wrapping_add(0x44))?);
    let salt = m.u16(at)?;
    if salt == 0 || i32::from(salt as i16) != (handle as i32) >> 16 {
        return Ok(0);
    }
    m.u32(at.wrapping_add(8))
}

/// A vitality read: the engine's no-object word with no object, 0 while
/// the body's flag bit 2 is set, else the float at `field`.
fn vitality(m: &dyn GuestMemory, handle: u32, field: u32) -> Result<Cell, MemFault> {
    let body = object_body(m, handle)?;
    if body == 0 {
        return Ok(Cell(m.u32(NO_OBJECT_VALUE)?));
    }
    if m.u8(body.wrapping_add(BODY_FLAGS))? >> 2 & 1 != 0 {
        return Ok(Cell(0));
    }
    Ok(Cell(m.u32(body.wrapping_add(field))?))
}

/// `0x002a1a20`: an object's health.
fn health(m: &mut dyn GuestMemory, call: &EngineCall<'_>) -> Result<Cell, MemFault> {
    vitality(m, call.arguments[0].0, BODY_HEALTH)
}

/// `0x002a1a90`: an object's shield.
fn shield(m: &mut dyn GuestMemory, call: &EngineCall<'_>) -> Result<Cell, MemFault> {
    vitality(m, call.arguments[0].0, BODY_SHIELD)
}

/// `0x002a4850` (`device_get_position`): the float in the device's body,
/// read by the handle's index alone (no salt, no bound), 0 for none.
fn device_position(m: &mut dyn GuestMemory, call: &EngineCall<'_>) -> Result<Cell, MemFault> {
    let handle = call.arguments[0].0;
    if handle == NONE {
        return Ok(Cell(0));
    }
    let body = unchecked_body(m, handle)?;
    Ok(Cell(m.u32(body.wrapping_add(DEVICE_POSITION))?))
}

/// The body of the object a handle's index names, with no salt or bound
/// check (the evaluators that skip `0x000badc0`).
fn unchecked_body(m: &dyn GuestMemory, handle: u32) -> Result<u32, MemFault> {
    let data = m.u32(m.u32(OBJECTS)?.wrapping_add(0x44))?;
    m.u32(data.wrapping_add((handle & 0xffff).wrapping_mul(12)).wrapping_add(8))
}

/// `0x002a3ce0` (`unit_in_vehicle`): the unit's seat word is not -1.
fn unit_in_vehicle(m: &mut dyn GuestMemory, call: &EngineCall<'_>) -> Result<Cell, MemFault> {
    let handle = call.arguments[0].0;
    if handle == NONE {
        return Ok(Cell(0));
    }
    let body = unchecked_body(m, handle)?;
    Ok(Cell(u32::from(m.u16(body.wrapping_add(UNIT_SEAT))? != 0xffff)))
}

/// `0x002a8d30` (`game_difficulty_get`): the game's difficulty when the
/// mode is the campaign's and it is above 1, else 1.
fn difficulty(m: &mut dyn GuestMemory, _: &EngineCall<'_>) -> Result<Cell, MemFault> {
    let game = m.u32(GAME_GLOBALS)?;
    let mut value = 1;
    if m.u32(game.wrapping_add(GAME_MODE))? == 1 {
        let held = m.u16(game.wrapping_add(GAME_DIFFICULTY))?;
        if held as i16 > 1 {
            value = held;
        }
    }
    Ok(Cell(u32::from(value)))
}

/// `0x002a95c0` (`structure_bsp_index`).
fn bsp_index(m: &mut dyn GuestMemory, _: &EngineCall<'_>) -> Result<Cell, MemFault> {
    Ok(Cell(u32::from(m.u16(BSP_INDEX)?)))
}

/// `0x002a9a30` (`game_is_cooperative`): the campaign mode with its co-op
/// byte set.
fn cooperative(m: &mut dyn GuestMemory, _: &EngineCall<'_>) -> Result<Cell, MemFault> {
    let game = m.u32(GAME_GLOBALS)?;
    let on = m.u32(game.wrapping_add(GAME_MODE))? == 1 && m.u8(game.wrapping_add(GAME_COOPERATIVE))? != 0;
    Ok(Cell(u32::from(on)))
}

/// `0x002a4e10` (`ai_get_object`, `ai_get_unit`): the unit of the first
/// actor the reference names, -1 for none.
fn ai_unit(m: &mut dyn GuestMemory, call: &EngineCall<'_>) -> Result<Cell, MemFault> {
    Ok(Cell(ai::first_unit(m, call.arguments[0].0)?))
}

/// `0x002a5940` (`ai_living_count`): the living members of the squads the
/// reference names.
fn ai_living_count(m: &mut dyn GuestMemory, call: &EngineCall<'_>) -> Result<Cell, MemFault> {
    Ok(Cell(u32::from(ai::counts(m, call.arguments[0].0, 0)?.sum as u16)))
}

/// `0x002a5ad0` (`ai_nonswarm_count`): the members of the squads above
/// their swarm share (the living over the total, floored at 0 by squad).
fn ai_nonswarm_count(m: &mut dyn GuestMemory, call: &EngineCall<'_>) -> Result<Cell, MemFault> {
    Ok(Cell(u32::from(ai::counts(m, call.arguments[0].0, 2)?.sum as u16)))
}

/// `0x002a5a10` (`ai_strength`): the members' strength over their count,
/// 0 with none.
fn ai_strength(m: &mut dyn GuestMemory, call: &EngineCall<'_>) -> Result<Cell, MemFault> {
    let c = ai::counts(m, call.arguments[0].0, 0)?;
    Ok(Cell(if c.members > 0 { (c.weighted / c.members as f32).to_bits() } else { 0 }))
}

/// `0x002a5b30` (`ai_actors`): `object_list_from_ai` (`0x00272ea0`).
fn ai_actors(m: &mut dyn GuestMemory, call: &EngineCall<'_>) -> Result<Cell, MemFault> {
    Ok(Cell(ai::object_list_from_ai(m, call.arguments[0].0)?))
}

/// `0x002a5d70` (`ai_vehicle_get`).
fn ai_vehicle(m: &mut dyn GuestMemory, call: &EngineCall<'_>) -> Result<Cell, MemFault> {
    Ok(Cell(ai::vehicle(m, call.arguments[0].0)?))
}

/// `0x002a5db0` (`ai_vehicle_get_from_starting_location`).
fn ai_vehicle_from_start(m: &mut dyn GuestMemory, call: &EngineCall<'_>) -> Result<Cell, MemFault> {
    Ok(Cell(ai::vehicle_from_start(m, call.arguments[0].0)?))
}
