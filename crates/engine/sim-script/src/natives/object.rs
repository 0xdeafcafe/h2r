//! Objects, devices and object lists (builtins at `0x2a1010`..`0x2a4910`).
//! Each body is checked against its evaluator's disassembly (`h2 disasm`).
//!
//! Two reads of an object differ, as in the original. A *checked* read
//! resolves the handle through the salt and the pool's bound
//! (`0x000badc0`); an *unchecked* one takes the handle's index alone, as
//! the evaluators that skip `0x000badc0` do. The host trait names which
//! each method is.
use super::{Body, Host, HostResult, NONE, Spec, VOID, answer, handle};
use hs::vm::Cell;

/// What a vitality read found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Vitality {
    /// No object for the handle.
    NoObject,
    /// The body's flag bit 2 is set: health and shield read as 0.
    Depleted,
    /// The float's bits.
    Value(u32),
}

/// The real the object-less vitality query answers (`[0x0045dbcc]`, -1.0).
pub const NO_OBJECT_REAL: u32 = 0xbf80_0000;

/// Object and list state the builtins reach.
pub trait ObjectHost {
    /// The objects of `list` in chain order, none for a list handle that
    /// names no list. The chain is the list's own; a body never walks
    /// past its end.
    fn list_objects(&mut self, list: u32) -> HostResult<Vec<u32>>;
    /// The count word of a list record (`+6`), read by the handle's index.
    fn list_count(&mut self, list: u32) -> HostResult<u16>;
    /// Checked read of body `+0xec`.
    fn object_health(&mut self, object: u32) -> HostResult<Vitality>;
    /// Checked read of body `+0xf0`.
    fn object_shield(&mut self, object: u32) -> HostResult<Vitality>;
    /// Unchecked read: the device's position float (`+0x140`).
    fn device_position(&mut self, device: u32) -> HostResult<u32>;
    /// Unchecked read of a device group's float (the group pool's `+4`).
    fn device_group_value(&mut self, group: u32) -> HostResult<u32>;
    /// Unchecked read: the parent handle (`+0x14`).
    fn object_parent(&mut self, object: u32) -> HostResult<u32>;
    /// Unchecked store: the phantom-power bit (`+0xc1` bit 2).
    fn set_phantom_power(&mut self, object: u32, on: bool) -> HostResult<()>;
    /// Unchecked store: the cannot-die bit (`+0x10b` bit 6).
    fn set_cannot_die(&mut self, object: u32, on: bool) -> HostResult<()>;
    /// Unchecked store: the deleted-when-deactivated bit (flags `+4`, bit 17).
    fn set_deleted_when_deactivated(&mut self, object: u32) -> HostResult<()>;
    /// Unchecked read: the shield's full value (`+0xe8`), bits.
    fn shield_maximum(&mut self, object: u32) -> HostResult<u32>;
    /// Unchecked store: the shield (`+0xf0`), bits.
    fn set_shield(&mut self, object: u32, bits: u32) -> HostResult<()>;
    /// Unchecked store: the shield-stun short (`+0x104`).
    fn set_shield_stun(&mut self, object: u32, ticks: u16) -> HostResult<()>;
    /// `0x000b9c60(object, hidden)`: set or clear body flag bit 0 (`+4`),
    /// by the unchecked handle, with the attach touches it makes.
    fn set_hidden(&mut self, object: u32, hidden: bool) -> HostResult<()>;
    /// `0x001ded60` then `0x001dedb0` for each: a new object list holding
    /// `objects`, each put at the head in turn. A full list pool is swept
    /// once; none when it stays full.
    fn new_list(&mut self, objects: &[u32]) -> HostResult<u32>;
    /// Put one object at the head of an allocated list (`0x001dedb0`).
    fn append_object(&mut self, list: u32, object: u32) -> HostResult<()>;
    /// `0x000b9dd0`: the object's world position (the float bits), from
    /// its unchecked body.
    fn object_position(&mut self, object: u32) -> HostResult<[u32; 3]>;
    /// The object iterator's next (`0x000baeb0`, no required flags): the
    /// first live object at or after pool index `cursor` whose type bit is
    /// in `types`, with the cursor to resume from; none at the pool's end.
    fn object_next(&mut self, types: u32, cursor: u16) -> HostResult<Option<(u32, u16)>>;
    /// `0x000b8540`: delete the object (and, as it does, its children).
    fn delete_object(&mut self, object: u32) -> HostResult<()>;
    /// The `width` bytes at body offset `at` of the object `object`
    /// names, zero-extended; none when a checked access finds no object.
    fn body_read(&mut self, object: u32, access: Access, at: u32, width: Width) -> HostResult<Option<u32>>;
    /// Store `width` bytes of `value` at body offset `at`; false when a
    /// checked access finds no object (nothing is stored).
    fn body_write(&mut self, object: u32, access: Access, at: u32, width: Width, value: u32)
        -> HostResult<bool>;
}

/// How an evaluator reaches an object body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// The handle's index alone, no salt or bound check.
    Unchecked,
    /// `0x000badc0(handle, types)`: the salt and the pool's bound must
    /// hold, and the bit `1 << type` of the object's type byte (`+3` of its
    /// datum) must be in `types`.
    Checked(u32),
}

/// The type masks the checked reads use.
pub mod types {
    /// Bipeds and vehicles, the objects a unit builtin takes.
    pub const UNIT: u32 = 0b11;
    /// Devices.
    pub const DEVICE: u32 = 0x80;
}

/// The width of a body access.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Width {
    Byte,
    Short,
    Long,
}

/// Set or clear `mask` in the `width` bytes at body offset `at`; nothing
/// when a checked access finds no object.
pub fn set_bits(
    h: &mut dyn Host,
    object: u32,
    access: Access,
    at: u32,
    mask: u32,
    on: bool,
    width: Width,
) -> HostResult<()> {
    if let Some(word) = h.body_read(object, access, at, width)? {
        let word = if on { word | mask } else { word & !mask };
        h.body_write(object, access, at, width, word)?;
    }
    Ok(())
}

/// The largest float (`[0x0044aed4]`), the distance walk's starting best.
const FURTHEST: u32 = 0x7f7f_ffff;

pub const SPECS: &[Spec] = &[
    Spec::new(0x002a_1010, "list_get", list_get as Body),
    Spec::new(0x002a_1060, "list_count", list_count),
    Spec::new(0x002a_29b0, "game_engine_get_game_object_list", game_engine_objects),
    Spec::new(0x002a_b980, "object_list_children_by_definition", children_by_definition),
    Spec::new(0x002a_1a20, "object_get_health", get_health),
    Spec::new(0x002a_1a90, "object_get_shield", get_shield),
    Spec::new(0x002a_4850, "device_get_position", device_get_position),
    Spec::new(0x002a_4910, "device_group_get", device_group_get),
    Spec::new(0x002a_1bd0, "object_get_parent", get_parent),
    Spec::new(0x002a_1850, "object_set_phantom_power", set_phantom_power),
    Spec::new(0x002a_1f90, "object_cannot_die", cannot_die),
    Spec::new(0x002a_1e20, "object_set_deleted_when_deactivated", set_deleted_when_deactivated),
    Spec::new(0x002a_1610, "object_hide", object_hide),
    Spec::new(0x002a_20c0, "object_cannot_take_damage", cannot_take_damage),
    Spec::new(0x002a_2100, "object_can_take_damage", can_take_damage),
    Spec::new(0x002a_2580, "object_set_shield", object_set_shield),
    Spec::new(0x002a_2660, "object_set_shield_stun_infinite", set_shield_stun_infinite),
    Spec::new(0x002a_2820, "objects_distance_to_object", distance_to_object),
    Spec::new(0x002a_2140, "object_flag_80000", flag_80000),
    Spec::new(0x002a_21e0, "object_flag_200000", flag_200000),
    Spec::new(0x002a_2230, "object_flag_1000000", flag_1000000),
    Spec::new(0x002a_2610, "object_set_shield_stun", set_shield_stun),
    Spec::new(0x002a_1b00, "object_scripting_set_shield_effect", set_shield_effect),
    Spec::new(0x002a_1e80, "object_model_target_destroyed", model_target_destroyed),
    Spec::new(0x002a_4780, "device_get_float_134", device_float_134),
    Spec::new(0x002a_1920, "object_byte19_flag_2", byte19_flag_2),
    Spec::new(0x002a_19a0, "object_byte19_flag_1", byte19_flag_1),
    Spec::new(0x002a_1b50, "object_byte_c0_flag_80_clear_on_true", byte_c0_flag_80),
    Spec::new(0x002a_46b0, "device_flag_10", device_flag_10),
    Spec::new(0x002a_4a20, "device_flag_4", device_flag_4),
];

bit_setter!(
    /// `0x002a2140` (callee `0x000bbf40`): bit 19 of the object flags (`+4`).
    flag_80000, Access::Unchecked, 4, 0x8_0000, false
);
bit_setter!(
    /// `0x002a21e0` (callee `0x000bc150`): bit 21 of the object flags.
    flag_200000, Access::Unchecked, 4, 0x20_0000, false
);
bit_setter!(
    /// `0x002a2230` (callee `0x000bbf80`): bit 24 of the object flags.
    flag_1000000, Access::Unchecked, 4, 0x100_0000, false
);
bit_setter!(
    /// `0x002a1920`: bit 1 of the byte `+0x19`.
    byte19_flag_2, Access::Unchecked, 0x19, 0x2, false, Width::Byte
);
bit_setter!(
    /// `0x002a19a0`: bit 0 of the byte `+0x19`.
    byte19_flag_1, Access::Unchecked, 0x19, 0x1, false, Width::Byte
);
bit_setter!(
    /// `0x002a1b50`: bit 7 of the byte `+0xc0`, which a true argument clears.
    byte_c0_flag_80, Access::Unchecked, 0xc0, 0x80, true, Width::Byte
);
bit_setter!(
    /// `0x002a46b0`: bit 4 of the device word `+0x1cc`, on a checked device.
    device_flag_10, Access::Checked(types::DEVICE), 0x1cc, 0x10, false
);
bit_setter!(
    /// `0x002a4a20`: bit 2 of the device word `+0x1cc`, on a checked device.
    device_flag_4, Access::Checked(types::DEVICE), 0x1cc, 0x4, false
);

/// `0x002a4780`: the float at `+0x134` of a device (no type check); 0.0 for
/// none.
fn device_float_134(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let device = handle(args, 0);
    if device == NONE {
        return Ok(Cell(0));
    }
    Ok(Cell(h.body_read(device, Access::Unchecked, 0x134, Width::Long)?.unwrap_or(0)))
}

/// `0x002a2610` (callee `0x002a0310`): the shield-stun short (`+0x104`) from
/// seconds: the tick rate (`[[0x00510c54] + 2]`) times the real, rounded by
/// the x87 (`fistp`, to nearest even; out of range is the indefinite
/// `0x80000000`), clamped to 0..=0x7ffe.
fn set_shield_stun(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let object = handle(args, 0);
    if object != NONE {
        let rate = h.ticks_per_second()?;
        let ticks = fistp(f32::from(rate) * args[1].real());
        h.set_shield_stun(object, ticks.clamp(0, 0x7ffe) as u16)?;
    }
    Ok(VOID)
}

/// The x87 `fistp` to a 32-bit integer in the default rounding mode.
pub(super) fn fistp(x: f32) -> i32 {
    let r = x.round_ties_even();
    if (-2_147_483_648.0..2_147_483_648.0).contains(&r) { r as i32 } else { i32::MIN }
}

/// `0x002a2820` (`objects_distance_to_object`, `0x0029fad0`): the smallest
/// distance from `object` to the list's objects, each position through
/// `0x000b9dd0`, the root taken in double precision and rounded to a
/// single, the best kept against the unrounded value. No object, an empty
/// list or a walk that improved nothing answers -1 (`[0x0045dbcc]`).
fn distance_to_object(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let (list, object) = (handle(args, 0), handle(args, 1));
    if object == NONE {
        return Ok(Cell(NO_OBJECT_REAL));
    }
    let reference = h.object_position(object)?;
    let objects = if list == NONE { Vec::new() } else { h.list_objects(list)? };
    let mut best = FURTHEST;
    for other in objects.into_iter().take_while(|&o| o != NONE) {
        let position = h.object_position(other)?;
        let d = |i: usize| f64::from(f32::from_bits(position[i])) - f64::from(f32::from_bits(reference[i]));
        let (dx, dy, dz) = (d(0), d(1), d(2));
        let distance = ((dx * dx + dz * dz) + dy * dy).sqrt();
        if f64::from(f32::from_bits(best)) > distance {
            best = (distance as f32).to_bits();
        }
    }
    Ok(Cell(if best == FURTHEST { NO_OBJECT_REAL } else { best }))
}

/// `0x002a1010` (`list_get`): the object `index` nodes into `list`; a
/// negative index is the first, one past the end answers -1.
fn list_get(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let list = handle(args, 0);
    if list == NONE {
        return Ok(Cell(NONE));
    }
    let index = args[1].short().max(0) as usize;
    Ok(Cell(h.list_objects(list)?.get(index).copied().unwrap_or(NONE)))
}

/// `0x002a1060` (`list_count`): the objects in `list`, 0 for none.
fn list_count(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let list = handle(args, 0);
    if list == NONE {
        return Ok(Cell(0));
    }
    Ok(Cell(u32::from(h.list_count(list)?)))
}

fn vitality(v: Vitality) -> Cell {
    match v {
        Vitality::NoObject => Cell(NO_OBJECT_REAL),
        Vitality::Depleted => Cell(0),
        Vitality::Value(bits) => Cell(bits),
    }
}

/// `0x002a1a20` (`object_get_health`, `unit_get_health`).
fn get_health(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    Ok(vitality(h.object_health(handle(args, 0))?))
}

/// `0x002a1a90` (`object_get_shield`, `unit_get_shield`).
fn get_shield(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    Ok(vitality(h.object_shield(handle(args, 0))?))
}

/// `0x002a4850` (`device_get_position`): 0 for none.
fn device_get_position(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let device = handle(args, 0);
    if device == NONE {
        return Ok(Cell(0));
    }
    Ok(Cell(h.device_position(device)?))
}

/// `0x002a4910` (`device_group_get`): no none test; the index alone.
fn device_group_get(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    Ok(Cell(h.device_group_value(handle(args, 0))?))
}

/// `0x002a1bd0` (`object_get_parent`): -1 for none.
fn get_parent(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let object = handle(args, 0);
    if object == NONE {
        return Ok(Cell(NONE));
    }
    Ok(Cell(h.object_parent(object)?))
}

/// `0x002a1610` (`object_hide`): a none object is skipped; the byte
/// argument is the flag (`0x000b9c60`).
fn object_hide(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let object = handle(args, 0);
    if object != NONE {
        h.set_hidden(object, args[1].0 as u8 != 0)?;
    }
    Ok(VOID)
}

/// The cannot-take-damage bit of the body word `+0x10a`.
const CANNOT_TAKE_DAMAGE: u32 = 0x80;
/// Body flags `+4` bit 26: a child that takes the parent's damage setting.
const FOLLOWS_PARENT: u32 = 1 << 26;

/// `0x000d87e0(list, on)`: for each object of the list (a none list is
/// skipped; the node values are read unchecked), set (`on`) or clear the
/// cannot-take-damage bit of the word `+0x10a`, then of each object of its
/// child chain (`+0x10`, next sibling `+0xc`) whose flags `+4` have bit 26.
fn set_damage_immunity(h: &mut dyn Host, list: u32, on: bool) -> HostResult<()> {
    if list == NONE {
        return Ok(());
    }
    let unchecked = Access::Unchecked;
    for object in h.list_objects(list)? {
        if object == NONE {
            break;
        }
        set_bits(h, object, unchecked, 0x10a, CANNOT_TAKE_DAMAGE, on, Width::Short)?;
        let mut child = h.body_read(object, unchecked, 0x10, Width::Long)?.unwrap_or(NONE);
        while child != NONE {
            if h.body_read(child, unchecked, 4, Width::Long)?.unwrap_or(0) & FOLLOWS_PARENT != 0 {
                set_bits(h, child, unchecked, 0x10a, CANNOT_TAKE_DAMAGE, on, Width::Short)?;
            }
            child = h.body_read(child, unchecked, 0xc, Width::Long)?.unwrap_or(NONE);
        }
    }
    Ok(())
}

/// `0x002a20c0` (`object_cannot_take_damage`): `0x000d87e0(list, 0)`, which
/// sets the bit.
fn cannot_take_damage(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    set_damage_immunity(h, handle(args, 0), true)?;
    Ok(VOID)
}

/// `0x002a2100` (`object_can_take_damage`): `0x000d87e0(list, 1)`, which
/// clears the bit.
fn can_take_damage(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    set_damage_immunity(h, handle(args, 0), false)?;
    Ok(VOID)
}

/// `0x002a1850` (`object_set_phantom_power`).
fn set_phantom_power(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let object = handle(args, 0);
    if object != NONE {
        h.set_phantom_power(object, args[1].boolean())?;
    }
    Ok(VOID)
}

/// `0x002a1f90` (`object_cannot_die`).
fn cannot_die(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let object = handle(args, 0);
    if object != NONE {
        h.set_cannot_die(object, args[1].boolean())?;
    }
    Ok(VOID)
}

/// `0x002a1e20` (`object_set_deleted_when_deactivated`).
fn set_deleted_when_deactivated(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let object = handle(args, 0);
    if object != NONE {
        h.set_deleted_when_deactivated(object)?;
    }
    Ok(VOID)
}

/// `0x002a2580` (`object_set_shield`): the fraction, clamped to 0..=1
/// (a NaN passes both tests and stays), times the shield's full value.
fn object_set_shield(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let object = handle(args, 0);
    if object != NONE {
        // `clamp` keeps a NaN, as the compares do.
        let fraction = args[1].real().clamp(0.0, 1.0);
        let maximum = f32::from_bits(h.shield_maximum(object)?);
        h.set_shield(object, (maximum * fraction).to_bits())?;
    }
    Ok(VOID)
}

/// The shield effect fields of an object body (`0x0010ad90`): the flags byte
/// and its active bit, the start and per-tick step reals, and the tick count
/// byte (`0xff` when no effect is set).
const SHIELD_EFFECT_FLAGS: u32 = 0x10b;
const SHIELD_EFFECT_ACTIVE: u32 = 0x08;
const SHIELD_EFFECT_START: u32 = 0xf4;
const SHIELD_EFFECT_STEP: u32 = 0xfc;
const SHIELD_EFFECT_TICKS: u32 = 0x108;
/// The most ticks an effect keeps (`cmp eax, 7Fh`).
const SHIELD_EFFECT_LIMIT: i32 = 0x7f;

/// `0x002a1b00` (`object_scripting_set_shield_effect`, callee `0x0010ad90`):
/// the object, the effect's amount and its seconds. A none object is
/// skipped. An amount and seconds that both compare equal to 0 clear the
/// effect (the active bit, both reals, and the ticks byte back to `0xff`).
/// Any other pair turns the seconds into ticks (the tick rate times the
/// real, `fistp`, capped at 0x7f; only the low byte is kept) and sets the
/// active bit. With no ticks the start is the amount and the step 0;
/// otherwise the step is the distance from the stored start to the amount
/// over the ticks as a signed byte, and the start stays.
fn set_shield_effect(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let object = handle(args, 0);
    if object == NONE {
        return Ok(VOID);
    }
    let unchecked = Access::Unchecked;
    let (amount, seconds) = (args[1].real(), args[2].real());
    if amount == 0.0 && seconds == 0.0 {
        set_bits(h, object, unchecked, SHIELD_EFFECT_FLAGS, SHIELD_EFFECT_ACTIVE, false, Width::Byte)?;
        h.body_write(object, unchecked, SHIELD_EFFECT_START, Width::Long, 0)?;
        h.body_write(object, unchecked, SHIELD_EFFECT_STEP, Width::Long, 0)?;
        h.body_write(object, unchecked, SHIELD_EFFECT_TICKS, Width::Byte, 0xff)?;
        return Ok(VOID);
    }
    let rate = h.ticks_per_second()?;
    let ticks = fistp(f32::from(rate) * seconds).min(SHIELD_EFFECT_LIMIT) as u8;
    h.body_write(object, unchecked, SHIELD_EFFECT_TICKS, Width::Byte, u32::from(ticks))?;
    if ticks == 0 {
        h.body_write(object, unchecked, SHIELD_EFFECT_START, Width::Long, amount.to_bits())?;
        h.body_write(object, unchecked, SHIELD_EFFECT_STEP, Width::Long, 0)?;
    } else {
        let start = h.body_read(object, unchecked, SHIELD_EFFECT_START, Width::Long)?.unwrap_or(0);
        let step = (amount - f32::from_bits(start)) / f32::from(ticks as i8);
        h.body_write(object, unchecked, SHIELD_EFFECT_STEP, Width::Long, step.to_bits())?;
    }
    set_bits(h, object, unchecked, SHIELD_EFFECT_FLAGS, SHIELD_EFFECT_ACTIVE, true, Width::Byte)?;
    Ok(VOID)
}

/// `0x002a1e80` (`object_model_target_destroyed`): the count of the model
/// targets named `name` that are gone, from the leaf `0x000d88f0`
/// (`generated::GeneratedHost::leaf_object_model_targets_destroyed`, the same count
/// `object_model_targets_destroyed` answers), is true when its short is above
/// 0 (`test ax, ax; setg`): a count past 0x7fff wraps negative and is false.
fn model_target_destroyed(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let destroyed = h.leaf_object_model_targets_destroyed(handle(args, 0), args[1].0)? as u16 as i16;
    Ok(answer(destroyed > 0))
}

/// `0x002a2660` (`object_set_shield_stun_infinite`): the stun short 0x7fff.
fn set_shield_stun_infinite(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let object = handle(args, 0);
    if object != NONE {
        h.set_shield_stun(object, 0x7fff)?;
    }
    Ok(VOID)
}

/// The game engine pointer, and the table of engine modes by the mode word
/// `+0xc14`; a null entry has no objects.
const GAME_ENGINE: u32 = 0x004e_9ae8;
const ENGINE_MODES: u32 = 0x0055_e4d0;
/// The most objects a list walk takes: the object pool's index space.
const WALK_LIMIT: u32 = 0x1_0000;

/// `0x2a29b0` (`0x0015e730`): a new list of the game engine's objects (count
/// `+0xc18`, a handle every `0x10` bytes from `+0xc1c`).
fn game_engine_objects(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    let list = h.new_list(&[])?;
    if list == NONE {
        return Ok(Cell(NONE));
    }
    let engine = h.sound_word(GAME_ENGINE)?;
    let mode = h.sound_word(engine.wrapping_add(0xc14))?;
    if h.sound_word(ENGINE_MODES.wrapping_add(mode.wrapping_mul(4)))? != 0 {
        let mut i = 0i32;
        let mut at = engine.wrapping_add(0xc1c);
        while i < h.sound_word(engine.wrapping_add(0xc18))? as i32 {
            let object = h.sound_word(at)?;
            h.append_object(list, object)?;
            at = at.wrapping_add(0x10);
            i += 1;
        }
    }
    Ok(Cell(list))
}

/// The long at `at` of the body the handle's index names.
fn linked(h: &mut dyn Host, object: u32, at: u32) -> HostResult<u32> {
    let word = h.body_read(object, Access::Unchecked, at, Width::Long)?;
    Ok(word.unwrap_or(NONE))
}

/// `0x2ab980` (`0x000bf950`, `0x000bf8f0`): a new list of the object's
/// descendants with the definition, all of them for a none definition. An
/// object comes before its next siblings (`+0xc`) and everything under them,
/// then its own children (`+0x10`).
fn children_by_definition(h: &mut dyn Host, a: &[Cell]) -> HostResult<Cell> {
    let (parent, definition) = (a[0].0, a[1].0);
    if parent == NONE {
        return Ok(Cell(NONE));
    }
    let list = h.new_list(&[])?;
    if list == NONE {
        return Ok(Cell(NONE));
    }
    let mut pending = vec![linked(h, parent, 0x10)?];
    for _ in 0..WALK_LIMIT {
        let Some(object) = pending.pop() else { break };
        if object == NONE {
            continue;
        }
        if linked(h, object, 0)? == definition || definition == NONE {
            h.append_object(list, object)?;
        }
        let sibling = linked(h, object, 0xc)?;
        let child = linked(h, object, 0x10)?;
        pending.extend([child, sibling].into_iter().filter(|&next| next != NONE));
    }
    Ok(Cell(list))
}
