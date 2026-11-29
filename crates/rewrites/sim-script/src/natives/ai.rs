//! AI builtins: the AI globals and the queries that walk actors and squads
//! (builtins at `0x2a4dc0`, `0x2a4e10`, `0x2a5940`..`0x2a5db0`). Each body is
//! checked against its evaluator's disassembly (`h2 disasm`). The `cs_`
//! family is another area's.
use super::object::{Access, Width};
use super::{Body, Host, HostResult, NONE, Spec, VOID, handle};
use hs::vm::Cell;

/// What `0x00273f30` totals over the squads an AI reference names.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Counts {
    /// The mode's sum: the living (`0`) or the total (`1`) of each squad's
    /// word, or the living above the total (`2`, floored at 0), by squad.
    pub sum: i32,
    /// The squads' members, and their strength: each squad's member count
    /// times its float at `+0x10`, summed.
    pub members: i32,
    pub weighted: f32,
}

/// AI state the builtins reach.
pub trait AiHost {
    /// The AI globals' dialogue byte (`[0x004f55d0] + 0x20`).
    fn set_dialogue_enabled(&mut self, enabled: u8) -> HostResult<()>;
    /// `0x00273f30(ai, mode, 0, 0)`.
    fn ai_counts(&mut self, ai: u32, mode: i16) -> HostResult<Counts>;
    /// `0x00272d90` then `0x00272e20`: the unit of the first actor an AI
    /// reference names, none for no actor.
    fn ai_first_unit(&mut self, ai: u32) -> HostResult<u32>;
    /// `0x00272ea0`'s walk: the objects it appends to its list, in the
    /// order it appends them (each actor's unit, then the objects of its
    /// link's chain).
    fn ai_objects(&mut self, ai: u32) -> HostResult<Vec<u32>>;
    /// `0x00275e20`: the vehicle an actor or member's unit is in, or none.
    fn ai_vehicle(&mut self, ai: u32) -> HostResult<u32>;
    /// `0x00272c90`: the first object placed for an encounter member, or
    /// none.
    fn ai_vehicle_from_start(&mut self, ai: u32) -> HostResult<u32>;
    /// `0x00275ad0`'s store: the actor `actor` (the actor pool's record, `0x888`
    /// bytes) takes `value` at `+0xb` when its byte `+0xa` is set.
    fn set_actor_byte_if_active(&mut self, actor: u32, value: u8) -> HostResult<()>;
}

/// The reference an object that has no actor answers (`0xc3e703e7`).
pub const NO_REFERENCE: u32 = 0xc3e7_03e7;

pub const SPECS: &[Spec] = &[
    Spec::new(0x002a_4dc0, "ai_dialogue_enable", dialogue_enable as Body),
    Spec::new(0x002a_4e10, "ai_get_object", get_unit),
    Spec::new(0x002a_5940, "ai_living_count", living_count),
    Spec::new(0x002a_5a10, "ai_strength", strength),
    Spec::new(0x002a_5ad0, "ai_nonswarm_count", nonswarm_count),
    Spec::new(0x002a_5b30, "ai_actors", actors),
    Spec::new(0x002a_5d70, "ai_vehicle_get", vehicle_get),
    Spec::new(0x002a_5db0, "ai_vehicle_get_from_starting_location", vehicle_from_start),
    Spec::new(0x002a_57b0, "unit_actor_byte", actor_byte),
    Spec::new(0x002a_5cb0, "object_get_ai", object_get_ai),
];

/// The actor word of an object body (`+0x12c`).
const BODY_ACTOR: u32 = 0x12c;

/// `0x002a57b0` (callee `0x00275ad0`): the unit's actor, when it has one,
/// takes the argument byte if it is active. A none unit or actor is
/// skipped.
fn actor_byte(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let unit = handle(args, 0);
    if unit != NONE {
        let actor = h.body_read(unit, Access::Unchecked, BODY_ACTOR, Width::Long)?.unwrap_or(NONE);
        if actor != NONE {
            h.set_actor_byte_if_active(actor, args[1].0 as u8)?;
        }
    }
    Ok(VOID)
}

/// `0x002a5cb0` (callee `0x00272ff0`): the reference to the actor of a
/// biped or vehicle (the actor word's index with bit 31), else
/// [`NO_REFERENCE`].
fn object_get_ai(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let object = handle(args, 0);
    if object == NONE {
        return Ok(Cell(NO_REFERENCE));
    }
    let kind = h.body_read(object, Access::Unchecked, 0xaa, Width::Byte)?.unwrap_or(0);
    // `shl edx, cl; test dl, 3`: the count is taken mod 32 and only the low
    // byte of the bit is tested.
    if (1u32 << (kind & 31)) as u8 & 3 == 0 {
        return Ok(Cell(NO_REFERENCE));
    }
    let actor = h.body_read(object, Access::Unchecked, BODY_ACTOR, Width::Long)?.unwrap_or(NONE);
    if actor == NONE {
        return Ok(Cell(NO_REFERENCE));
    }
    Ok(Cell((actor & 0xffff) | 0x8000_0000))
}

/// `0x002a4dc0` (`ai_dialogue_enable`): the argument byte as it is.
fn dialogue_enable(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    h.set_dialogue_enabled(args[0].0 as u8)?;
    Ok(VOID)
}

/// `0x002a4e10` (`ai_get_object`, `ai_get_unit`): the unit of the first
/// actor the reference names, none for none.
fn get_unit(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let ai = handle(args, 0);
    if ai == NONE {
        return Ok(Cell(NONE));
    }
    Ok(Cell(h.ai_first_unit(ai)?))
}

/// `0x002a5940` (`ai_living_count`): the living members of the squads the
/// reference names, as a short.
fn living_count(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    Ok(Cell(u32::from(h.ai_counts(handle(args, 0), 0)?.sum as u16)))
}

/// `0x002a5ad0` (`ai_nonswarm_count`): the living above the total, floored
/// at 0 by squad.
fn nonswarm_count(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    Ok(Cell(u32::from(h.ai_counts(handle(args, 0), 2)?.sum as u16)))
}

/// `0x002a5a10` (`ai_strength`): the members' strength over their count,
/// 0 with none.
fn strength(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let c = h.ai_counts(handle(args, 0), 0)?;
    Ok(Cell(if c.members > 0 { (c.weighted / c.members as f32).to_bits() } else { 0 }))
}

/// `0x002a5b30` (`ai_actors`): `object_list_from_ai` (`0x00272ea0`), none
/// for none.
fn actors(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let ai = handle(args, 0);
    if ai == NONE {
        return Ok(Cell(NONE));
    }
    let objects = h.ai_objects(ai)?;
    Ok(Cell(h.new_list(&objects)?))
}

/// `0x002a5d70` (`ai_vehicle_get`).
fn vehicle_get(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    Ok(Cell(h.ai_vehicle(handle(args, 0))?))
}

/// `0x002a5db0` (`ai_vehicle_get_from_starting_location`).
fn vehicle_from_start(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    Ok(Cell(h.ai_vehicle_from_start(handle(args, 0))?))
}
