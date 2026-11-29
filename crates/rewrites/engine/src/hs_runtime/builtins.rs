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
//! | `0x2a0e40` | `volume_test_object` | [`volume_test_object`] |
//! | `0x2a0ec0` | `volume_test_objects` | [`volume_test_list`] |
//! | `0x2a0f20` | `volume_test_objects_all` | [`volume_test_list_all`] |
//! | `0x2a2820` | `objects_distance_to_object` | [`objects_distance`] |
use super::ai;
use super::{
    COUNT, EngineCall, FIRST, GAME_GLOBALS, GuestEngine, NODE_NEXT, NODE_OBJECT, NODES,
    OBJECT_NAME_LIMIT, OBJECT_NAMES, OBJECTS,
};
use crate::fog_layers;
use crate::players_phases::{PLAYER_SIZE, PLAYERS, UNIT};
use guest_layout::datum::DatumArray;
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points;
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
    (0x002a_0e40, "volume_test_object", volume_test_object),
    (0x002a_0ec0, "volume_test_objects", volume_test_list),
    (0x002a_0f20, "volume_test_objects_all", volume_test_list_all),
    (0x002a_2820, "objects_distance_to_object", objects_distance),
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

/// The scenario's trigger-volume block (`+0x10c`) and a record's stride.
const VOLUMES: u32 = 0x10c;
const VOLUME: u32 = 0x44;
/// The tag-instance table: `+8` of a 16-byte entry is the tag's data.
const TAG_ENTRIES: u32 = 0x004e_3b44;
/// A trigger volume record: the object-name index (`+4`, -1 none), the
/// marker id (`+8`), the two axes (`+0xc` first, `+0x18` third), the
/// position (`+0x24`) and the extents (`+0x30`, `+0x34`, `+0x38`).
const AXIS_FIRST: u32 = 0xc;
const AXIS_THIRD: u32 = 0x18;
const CENTER: u32 = 0x24;
const EXTENTS: u32 = 0x30;
/// An object body's node-matrix array offset (signed), a matrix's stride,
/// and the model tag's marker-record count, array and stride.
const NODE_MATRICES: u32 = 0x116;
const NODE_MATRIX: u32 = 0x34;
const MARKER_COUNT: u32 = 0x78;
const MARKERS: u32 = 0x7c;
const MARKER: u32 = 0x5c;
/// The object position a volume test reads.
const POSITION: u32 = 0x30;

/// `0x001420f0`: the transform of unit scale whose first axis is `first`,
/// second axis the cross of `third` and `first`, third axis `third`, at
/// `center` (13 words: scale, three axes, the point).
fn volume_axes(third: [u32; 3], first: [u32; 3], center: [u32; 3]) -> [u32; 13] {
    let f = |v: [u32; 3], i: usize| f32::from_bits(v[i]);
    [
        1.0f32.to_bits(),
        first[0],
        first[1],
        first[2],
        (f(first, 2) * f(third, 1) - f(third, 2) * f(first, 1)).to_bits(),
        (f(third, 2) * f(first, 0) - f(first, 2) * f(third, 0)).to_bits(),
        (f(third, 0) * f(first, 1) - f(third, 1) * f(first, 0)).to_bits(),
        third[0],
        third[1],
        third[2],
        center[0],
        center[1],
        center[2],
    ]
}

/// `0x0016da90(datum, id)`: the index of the marker `id` in the model tag
/// `datum`'s record list (`+0x78` count, `+0x7c` array), or -1.
fn volume_marker(m: &dyn GuestMemory, datum: u32, id: u32) -> Result<i32, MemFault> {
    if datum == NONE {
        return Ok(-1);
    }
    let entries = m.u32(TAG_ENTRIES)?;
    let tag = m.u32(
        entries.wrapping_add((datum & 0xffff).wrapping_mul(0x10)).wrapping_add(8),
    )?;
    let count = m.i32(tag.wrapping_add(MARKER_COUNT))?;
    let array = m.u32(tag.wrapping_add(MARKERS))?;
    for i in 0..count {
        if m.u32(array.wrapping_add(i as u32 * MARKER))? == id {
            return Ok(i);
        }
    }
    Ok(-1)
}

/// `0x0011c380`: the volume's world transform, or none when its
/// attachment is missing. A volume that names no object builds its own
/// axes (`0x1420f0`); one that does resolves the name to an object, finds
/// the marker its `+8` word names in the object's model (`0x16da90`), and
/// composes the marker's node matrix over the volume's own transform
/// (`0x142a60`).
fn volume_matrix(m: &dyn GuestMemory, record: u32) -> Result<Option<[u32; 13]>, MemFault> {
    let axes = |m: &dyn GuestMemory| -> Result<[u32; 13], MemFault> {
        let word = |at: u32| -> Result<[u32; 3], MemFault> {
            Ok([m.u32(at)?, m.u32(at + 4)?, m.u32(at + 8)?])
        };
        Ok(volume_axes(
            word(record + AXIS_THIRD)?,
            word(record + AXIS_FIRST)?,
            word(record + CENTER)?,
        ))
    };
    let name = m.u16(record.wrapping_add(4))? as i16;
    if name == -1 {
        return Ok(Some(axes(m)?));
    }
    if !(0..OBJECT_NAME_LIMIT).contains(&name) {
        return Ok(None);
    }
    let object = m.u32(m.u32(OBJECT_NAMES)?.wrapping_add(name as u32 * 4))?;
    if object == NONE {
        return Ok(None);
    }
    let body = unchecked_body(m, object)?;
    let entries = m.u32(TAG_ENTRIES)?;
    let definition = m.u32(
        entries
            .wrapping_add((m.u32(body)? & 0xffff).wrapping_mul(0x10))
            .wrapping_add(8),
    )?;
    let marker = volume_marker(
        m,
        m.u32(definition.wrapping_add(0x38))?,
        m.u32(record.wrapping_add(8))?,
    )?;
    if marker == -1 {
        return Ok(None);
    }
    let out = axes(m)?;
    let at = body
        .wrapping_add(m.u16(body.wrapping_add(NODE_MATRICES))? as i16 as i32 as u32)
        .wrapping_add((marker as u16 as i32 as u32).wrapping_mul(NODE_MATRIX));
    let mut node = [0u32; 13];
    for (i, word) in node.iter_mut().enumerate() {
        *word = m.u32(at.wrapping_add(i as u32 * 4))?;
    }
    Ok(Some(fog_layers::compose(&node, &out)))
}

/// `0x0011c470`: the position (three floats in memory) is inside the
/// volume `volume`. A zero scale answers false; a scale other than 1
/// divides the offset by it, and each axis coordinate of the offset must
/// be strictly between 0 and the volume's extent.
fn volume_contains(m: &dyn GuestMemory, volume: i32, position: u32) -> Result<bool, MemFault> {
    let scenario = m.u32(points::SCENARIO.base)?;
    let record = m
        .u32(scenario.wrapping_add(VOLUMES))?
        .wrapping_add((volume as u32).wrapping_mul(VOLUME));
    let Some(t) = volume_matrix(m, record)? else {
        return Ok(false);
    };
    let scale = f32::from_bits(t[0]);
    if scale == 0.0 {
        return Ok(false);
    }
    let offset = |i: usize| -> Result<f32, MemFault> {
        Ok(f32::from_bits(m.u32(position.wrapping_add(i as u32 * 4))?) - f32::from_bits(t[10 + i]))
    };
    let mut d = [offset(0)?, offset(1)?, offset(2)?];
    if scale != 1.0 {
        let inverse = 1.0 / scale;
        d = [d[0] * inverse, d[1] * inverse, d[2] * inverse];
    }
    // Each extent: `(z·cz + y·cy) + x·cx`, the evaluator's own order.
    let extent = |axis: usize| {
        let c = |i: usize| f32::from_bits(t[1 + 3 * axis + i]);
        (c(2) * d[2] + c(1) * d[1]) + c(0) * d[0]
    };
    let (x, y, z) = (extent(0), extent(1), extent(2));
    let held = |i: usize| -> Result<f32, MemFault> { Ok(f32::from_bits(m.u32(record.wrapping_add(EXTENTS + i as u32 * 4))?)) };
    Ok(x > 0.0 && y > 0.0 && z > 0.0 && held(0)? > x && held(1)? > y && held(2)? > z)
}

/// `0x2a0e40` (`volume_test_object`): the object's position is inside the
/// trigger volume; no object answers false.
fn volume_test_object(m: &mut dyn GuestMemory, call: &EngineCall<'_>) -> Result<Cell, MemFault> {
    let volume = call.arguments[0].0 as u16 as i16 as i32;
    let object = call.arguments[1].0;
    if object == NONE {
        return Ok(Cell(0));
    }
    let body = unchecked_body(m, object)?;
    let position = body.wrapping_add(POSITION);
    Ok(Cell(u32::from(volume_contains(m, volume, position)?)))
}

/// `0x29f6c0`: the objects of `list` against the volume, in chain order —
/// the first one inside (`all` clear) or every one of them (`all` set);
/// an empty list answers `all`.
fn volume_test_walk(
    m: &mut dyn GuestMemory,
    volume: i32,
    list: u32,
    all: bool,
) -> Result<Cell, MemFault> {
    let nodes = DatumArray::at(m.u32(NODES)?);
    // The node the next step tests; `0x001dee80` advances it and answers
    // its object.
    let mut cursor = if list == NONE {
        NONE
    } else {
        m.u32(GuestEngine::list(m, list)?.wrapping_add(FIRST))?
    };
    let step = |m: &dyn GuestMemory, cursor: &mut u32| -> Result<u32, MemFault> {
        if *cursor == NONE {
            return Ok(NONE);
        }
        let at = nodes.element_addr(m, (*cursor & 0xffff) as i32)?;
        let object = m.u32(at.wrapping_add(NODE_OBJECT))?;
        *cursor = m.u32(at.wrapping_add(NODE_NEXT))?;
        Ok(object)
    };
    let mut object = step(m, &mut cursor)?;
    while object != NONE {
        let body = unchecked_body(m, object)?;
        if volume_contains(m, volume, body.wrapping_add(POSITION))? {
            if !all {
                return Ok(Cell(1));
            }
        } else if all {
            return Ok(Cell(0));
        }
        object = step(m, &mut cursor)?;
    }
    Ok(Cell(u32::from(all)))
}

/// `0x2a0ec0` (`volume_test_objects`).
fn volume_test_list(m: &mut dyn GuestMemory, call: &EngineCall<'_>) -> Result<Cell, MemFault> {
    let volume = call.arguments[0].0 as u16 as i16 as i32;
    volume_test_walk(m, volume, call.arguments[1].0, false)
}

/// `0x2a0f20` (`volume_test_objects_all`).
fn volume_test_list_all(m: &mut dyn GuestMemory, call: &EngineCall<'_>) -> Result<Cell, MemFault> {
    let volume = call.arguments[0].0 as u16 as i16 as i32;
    volume_test_walk(m, volume, call.arguments[1].0, true)
}

/// The largest float, `[0x44aed4]`: the distance walk's starting best.
const FURTHEST: u32 = 0x0044_aed4;
/// An object's own position (no parent) and its local one (with).
const OWN_POSITION: u32 = 0x64;
/// The parent handle and the node the object occupies in it (a signed
/// byte).
const PARENT: u32 = 0x14;
const PARENT_NODE: u32 = 0x18;

/// `0x000b9dd0`: the object's world position into `out`. An object with
/// no parent copies its own `+0x64`; one with a parent scales its local
/// position by the parent node matrix's scale (unless it is 1) and takes
/// it through the matrix — the node the byte `+0x18` names, in the
/// parent's array at `+0x116`.
fn object_position(m: &dyn GuestMemory, object: u32, out: &mut [u32; 3]) -> Result<(), MemFault> {
    let body = unchecked_body(m, object)?;
    let parent = m.u32(body.wrapping_add(PARENT))?;
    if parent == NONE {
        for (i, word) in out.iter_mut().enumerate() {
            *word = m.u32(body.wrapping_add(OWN_POSITION + i as u32 * 4))?;
        }
        return Ok(());
    }
    let local = [
        m.u32(body.wrapping_add(OWN_POSITION))?,
        m.u32(body.wrapping_add(OWN_POSITION + 4))?,
        m.u32(body.wrapping_add(OWN_POSITION + 8))?,
    ];
    let node = m.u8(body.wrapping_add(PARENT_NODE))? as i8 as i32 as u32;
    let parent_body = unchecked_body(m, parent)?;
    let at = parent_body
        .wrapping_add(m.u16(parent_body.wrapping_add(NODE_MATRICES))? as i16 as i32 as u32)
        .wrapping_add(node.wrapping_mul(NODE_MATRIX));
    let mut matrix = [0f32; 13];
    for (i, v) in matrix.iter_mut().enumerate() {
        *v = f32::from_bits(m.u32(at.wrapping_add(i as u32 * 4))?);
    }
    let t = |i: usize| matrix[i];
    let scale = t(0);
    let f = |i: usize| f32::from_bits(local[i]);
    // The components take the scale unless it is exactly 1.
    let mut d = [f(0), f(1), f(2)];
    if scale != 1.0 {
        d = [d[0] * scale, d[1] * scale, d[2] * scale];
    }
    for (i, word) in out.iter_mut().enumerate() {
        *word = (((t(7 + i) * d[2] + t(4 + i) * d[1]) + t(1 + i) * d[0]) + t(10 + i)).to_bits();
    }
    Ok(())
}

/// `0x29fad0`, from `0x2a2820` (`objects_distance_to_object`): the
/// smallest distance from `object` to the objects of `list` — each
/// position through `0x000b9dd0`, the root in the x87's double precision
/// rounded to a single, the best kept against the unrounded value. No
/// object, an empty list or a walk that improved nothing answers -1 (the
/// word at `[0x45dbcc]`).
fn objects_distance(m: &mut dyn GuestMemory, call: &EngineCall<'_>) -> Result<Cell, MemFault> {
    let (list, object) = (call.arguments[0].0, call.arguments[1].0);
    if object == NONE {
        return Ok(Cell(m.u32(NO_OBJECT_VALUE)?));
    }
    let mut reference = [0u32; 3];
    object_position(m, object, &mut reference)?;
    let furthest = m.u32(FURTHEST)?;
    let mut best = furthest;
    let nodes = DatumArray::at(m.u32(NODES)?);
    // The node the next step tests; `0x001dee80` advances it and answers
    // its object.
    let mut cursor = if list == NONE {
        NONE
    } else {
        m.u32(GuestEngine::list(m, list)?.wrapping_add(FIRST))?
    };
    let step = |m: &dyn GuestMemory, cursor: &mut u32| -> Result<u32, MemFault> {
        if *cursor == NONE {
            return Ok(NONE);
        }
        let at = nodes.element_addr(m, (*cursor & 0xffff) as i32)?;
        let object = m.u32(at.wrapping_add(NODE_OBJECT))?;
        *cursor = m.u32(at.wrapping_add(NODE_NEXT))?;
        Ok(object)
    };
    let mut object = step(m, &mut cursor)?;
    loop {
        if object == NONE {
            break;
        }
        let mut position = [0u32; 3];
        object_position(m, object, &mut position)?;
        let d = |i: usize| {
            f64::from(f32::from_bits(position[i])) - f64::from(f32::from_bits(reference[i]))
        };
        let (dx, dy, dz) = (d(0), d(1), d(2));
        let distance = ((dx * dx + dz * dz) + dy * dy).sqrt();
        if f64::from(f32::from_bits(best)) > distance {
            best = (distance as f32).to_bits();
        }
        object = step(m, &mut cursor)?;
    }
    let none = m.u32(NO_OBJECT_VALUE)?;
    Ok(Cell(if best == furthest { none } else { best }))
}
