//! Retail object and unit commands with their leaves folded in. Each
//! follows its guest instructions over guest memory and makes no guest call.

use super::Outcome;
use crate::light_constants::{Error, Sse, X87};
use guest_layout::memory::{GuestMemory, MemFault};
use hs::vm::{Cell, EngineCall};

/// The guest's floating point state: every exception masked, and x87 at
/// 53-bit precision.
const MXCSR: u32 = 0x1f80;
const CONTROL: u16 = 0x027f;

/// The object table and tag instance pointers.
const OBJECTS: u32 = 0x004e_0300;
const TAGS: u32 = 0x004e_3b44;
/// Scripted object functions A through D are consecutive world floats.
const OBJECT_GLOBALS: u32 = 0x004d_e2f4;
/// Thirteen emotional state names, in animation slot order.
const EMOTION_NAMES: u32 = 0x0044_08bc;
const DEFAULT_EMOTION: u32 = 0x0700_0001;
/// The game globals pointer the flip angle hangs from.
const SCENARIO_GLOBALS: u32 = 0x004e_034c;
/// The time globals pointer: the tick rate is the word `+2`.
const TIME: u32 = 0x0051_0c54;
/// Image constants: the weapon blend's units (1/30), 1.0, the pinned
/// vitality and the angle the flip angle is taken from.
const SECONDS: u32 = 0x0045_dc6c;
const ONE: u32 = 0x0045_dbc0;
const PINNED: u32 = 0x0045_df24;
const FLIP_BASE: u32 = 0x0041_23ec;

const NONE: u32 = u32::MAX;

type Body = fn(&mut dyn GuestMemory, &[Cell]) -> Result<Cell, MemFault>;

/// Every evaluator here, in address order.
#[rustfmt::skip]
const METHODS: &[(u32, &str, Body)] = &[
    (0x002a_1660, "object_set_shadowless", set_shadowless),
    (0x002a_16b0, "scripted_object_function_set", set_object_function),
    (0x002a_2010, "object_vitality_pinned", vitality_pinned),
    (0x002a_3bd0, "unit_set_emotion_animation", set_emotion_animation),
    (0x002a_4440, "unit_lower_weapon", lower_weapon),
    (0x002a_4490, "unit_raise_weapon", raise_weapon),
    (0x002a_60f0, "ai_vehicle_overturned", vehicle_overturned),
];

pub(super) fn evaluators() -> impl Iterator<Item = (u32, &'static str)> {
    METHODS.iter().map(|m| (m.0, m.1))
}

pub(super) fn run(m: &mut dyn GuestMemory, call: &EngineCall<'_>) -> Option<Outcome> {
    let index = METHODS.binary_search_by_key(&call.evaluate, |m| m.0).ok()?;
    Some(Outcome::Done((METHODS[index].2)(m, call.arguments)))
}

fn fault(error: Error) -> MemFault {
    match error {
        Error::Memory(fault) => fault,
        _ => MemFault {
            addr: 0,
            len: 4,
            write: false,
        },
    }
}

/// The body of the object `datum`.
fn object(m: &dyn GuestMemory, datum: u32) -> Result<u32, MemFault> {
    let table = m.u32(OBJECTS)?;
    let headers = m.u32(table.wrapping_add(0x44))?;
    m.u32(headers.wrapping_add((datum & 0xffff) * 12 + 8))
}

/// The data of the tag `datum`.
fn tag(m: &dyn GuestMemory, datum: u32) -> Result<u32, MemFault> {
    let tags = m.u32(TAGS)?;
    m.u32(tags.wrapping_add((datum & 0xffff) << 4).wrapping_add(8))
}

/// `0x000b9d70`: force the object's shadow off, or restore the
/// definition's choice.
fn set_shadowless(m: &mut dyn GuestMemory, a: &[Cell]) -> Result<Cell, MemFault> {
    let datum = a[0].0;
    if datum == NONE {
        return Ok(Cell::ZERO);
    }
    let body = object(m, datum)?;
    let shadowless = if a[1].0 as u8 != 0 {
        true
    } else {
        let definition = tag(m, m.u32(body)?)?;
        m.u8(definition.wrapping_add(2))? & 1 != 0
    };
    let at = body.wrapping_add(4);
    let flags = m.u32(at)?;
    m.set_u32(
        at,
        if shadowless {
            flags | 0x1_0000
        } else {
            flags & !0x1_0000
        },
    )?;
    Ok(Cell::ZERO)
}

/// `0x002a16b0`: the two ordered comparisons keep the input bits for
/// negative zero and for unordered values, including signalling NaNs.
fn set_object_function(m: &mut dyn GuestMemory, a: &[Cell]) -> Result<Cell, MemFault> {
    let index = a[0].0;
    if index >= 4 {
        return Ok(Cell::ZERO);
    }
    let input = a[1].0;
    let mut sse = Sse { mxcsr: MXCSR };
    let value = if sse.above(0, input).map_err(fault)? {
        0
    } else {
        let one = m.u32(ONE)?;
        if sse.above(input, one).map_err(fault)? {
            one
        } else {
            input
        }
    };
    let globals = m.u32(OBJECT_GLOBALS)?;
    m.set_u32(globals.wrapping_add(0x70 + 4 * index), value)?;
    Ok(Cell::ZERO)
}

/// `0x000d5b60`: the object's damage information, or 0.
fn damage_information(m: &dyn GuestMemory, datum: u32) -> Result<u32, MemFault> {
    let body = object(m, datum)?;
    let definition = tag(m, m.u32(body)?)?;
    let model = m.u32(definition.wrapping_add(0x38))?;
    if model == NONE {
        return Ok(0);
    }
    let data = tag(m, model)?;
    if m.u32(data.wrapping_add(0x60))? as i32 <= 0 {
        return Ok(0);
    }
    m.u32(data.wrapping_add(0x64))
}

/// `0x000dc310`: whether an object that cannot die has no vitality left.
/// Only its own flag (bit 14 of `+0x10a`) or bit 7 of its damage
/// information lets it be pinned.
fn vitality_pinned(m: &mut dyn GuestMemory, a: &[Cell]) -> Result<Cell, MemFault> {
    let datum = a[0].0;
    if datum == NONE {
        return Ok(Cell::ZERO);
    }
    let body = object(m, datum)?;
    let information = damage_information(m, datum)?;
    if m.u16(body.wrapping_add(0x10a))? & 0x4000 == 0
        && (information == 0 || m.u8(information)? & 0x80 == 0)
    {
        return Ok(Cell::ZERO);
    }
    // `comiss` then `jb`: false when unordered.
    let limit = f32::from_bits(m.u32(PINNED)?);
    let vitality = f32::from_bits(m.u32(body.wrapping_add(0xec))?);
    Ok(Cell(u32::from(limit >= vitality)))
}

/// `0x0010e9a0` resolves the name before touching the unit. This caller
/// supplies a weight of one and a one-second blend to `0x0010e9f0`.
fn set_emotion_animation(m: &mut dyn GuestMemory, a: &[Cell]) -> Result<Cell, MemFault> {
    let datum = a[0].0;
    if datum == NONE {
        return Ok(Cell::ZERO);
    }
    let name = a[1].0;
    let mut slot = u16::MAX;
    if name != DEFAULT_EMOTION {
        for index in 0..13 {
            if m.u32(EMOTION_NAMES + 4 * index)? == name {
                slot = index as u16;
                break;
            }
        }
    }
    let body = object(m, datum)?;
    let offset = i32::from(m.u16(body.wrapping_add(0x33e))? as i16);
    let state = body.wrapping_add(offset as u32);
    if m.u32(state.wrapping_add(0x5c))? >> 16 == 0xffff {
        return Ok(Cell::ZERO);
    }
    m.set_u16(state.wrapping_add(0x6c), slot)?;
    let weight = if slot == u16::MAX {
        0
    } else {
        1.0f32.to_bits()
    };
    m.set_u32(state.wrapping_add(0x68), weight)?;

    let time = m.u32(TIME)?;
    let mut sse = Sse { mxcsr: MXCSR };
    let rate = sse
        .int(i32::from(m.u16(time.wrapping_add(2))? as i16))
        .map_err(fault)?;
    let step = sse.div(m.u32(ONE)?, rate).map_err(fault)?;
    m.set_u32(state.wrapping_add(0x60), step)?;
    m.set_u32(state.wrapping_add(0x64), 0)?;
    Ok(Cell::ZERO)
}

fn lower_weapon(m: &mut dyn GuestMemory, a: &[Cell]) -> Result<Cell, MemFault> {
    weapon_blend(m, a, true)
}

fn raise_weapon(m: &mut dyn GuestMemory, a: &[Cell]) -> Result<Cell, MemFault> {
    weapon_blend(m, a, false)
}

/// `0x0011ab10` (lower) and `0x0011aac0` (raise), with `0x001d9240`: start
/// the unit's weapon blend over a duration in thirtieths of a second. The
/// state is the weight `+0`, the duration `+1` and the direction `+3`.
fn weapon_blend(m: &mut dyn GuestMemory, a: &[Cell], lower: bool) -> Result<Cell, MemFault> {
    let datum = a[0].0;
    if datum == NONE {
        return Ok(Cell::ZERO);
    }
    let body = object(m, datum)?;
    let mut sse = Sse { mxcsr: MXCSR };
    let units = sse.int(i32::from(a[1].0 as u16 as i16)).map_err(fault)?;
    let seconds = sse.mul(units, m.u32(SECONDS)?).map_err(fault)?;
    let offset = i32::from(m.u16(body.wrapping_add(0x33e))? as i16);
    let state = body.wrapping_add(0x88).wrapping_add(offset as u32);

    let time = m.u32(TIME)?;
    let rate = sse
        .int(i32::from(m.u16(time.wrapping_add(2))? as i16))
        .map_err(fault)?;
    let ticks = sse.mul(rate, seconds).map_err(fault)?;
    let mut x87 = X87::new(CONTROL);
    x87.fld(ticks).map_err(fault)?;
    let ticks = x87.fistp_m32().map_err(fault)?.clamp(1, 0x7f);
    let duration = ticks - 1;
    if duration <= 0 {
        m.set_u8(state.wrapping_add(1), 0)?;
        m.set_u8(state, 0)?;
        m.set_u8(state.wrapping_add(3), 0)?;
        return Ok(Cell::ZERO);
    }

    let running = m.u8(state.wrapping_add(1))? as i8;
    if running != 0
        && m.u8(state.wrapping_add(3))? & 1 == u8::from(lower)
        && i32::from(running) == duration
    {
        return Ok(Cell::ZERO);
    }
    let weight = if running != 0 {
        // Carry the fraction done over to the new duration.
        let one = m.u32(ONE)?;
        let mut over = sse.int(i32::from(running)).map_err(fault)?;
        if !sse.above(over, one).map_err(fault)? {
            over = one;
        }
        let weight = sse.int(i32::from(m.u8(state)? as i8)).map_err(fault)?;
        let fraction = sse.div(weight, over).map_err(fault)?;
        let span = sse.int(duration - 1).map_err(fault)?;
        let scaled = sse.mul(fraction, span).map_err(fault)?;
        // At most 128 * 125 in size, so the truncation is `cvttss2si`'s.
        f32::from_bits(scaled) as i32 as u8
    } else if lower {
        1
    } else {
        (duration - 1) as u8
    };
    m.set_u8(state.wrapping_add(1), duration as u8)?;
    m.set_u8(state, weight)?;
    m.set_u8(state.wrapping_add(3), u8::from(lower))?;
    Ok(Cell::ZERO)
}

/// `0x000f5dc0`: whether the vehicle's up component is below the cosine of
/// the scenario's flip angle taken from the image's base angle.
fn vehicle_overturned(m: &mut dyn GuestMemory, a: &[Cell]) -> Result<Cell, MemFault> {
    let datum = a[0].0;
    if datum == NONE {
        return Ok(Cell::ZERO);
    }
    let body = object(m, datum)?;
    let globals = m.u32(SCENARIO_GLOBALS)?;
    let physics = m.u32(globals.wrapping_add(0xf4))?;
    let mut x87 = X87::new(CONTROL);
    x87.fld(m.u32(FLIP_BASE)?).map_err(fault)?;
    x87.arith_m(x87::abi::arith_op::SUB, m.u32(physics.wrapping_add(0x70))?)
        .map_err(fault)?;
    x87.fcos().map_err(fault)?;
    x87.fld(m.u32(body.wrapping_add(0x84))?).map_err(fault)?;
    x87.fxch(1).map_err(fault)?;
    // `jbe`: false with CF or ZF, which unordered sets too.
    let flags = x87.fcomip(1).map_err(fault)?;
    Ok(Cell(u32::from(flags & 0x41 == 0)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::memory::FlatMemory;

    const TABLE: u32 = 0x0060_0000;
    const HEADERS: u32 = 0x0061_0000;
    const BODY: u32 = 0x0062_0000;
    const CLOCK: u32 = 0x0063_0000;
    const STATE: u32 = BODY + 0x288;

    fn world() -> FlatMemory {
        let mut m = FlatMemory::new(0x0040_0000, 0x0030_0000);
        m.set_u32(OBJECTS, TABLE).unwrap();
        m.set_u32(TABLE + 0x44, HEADERS).unwrap();
        m.set_u32(HEADERS + 8, BODY).unwrap();
        m.set_u16(BODY + 0x33e, 0x200).unwrap();
        m.set_u32(TIME, CLOCK).unwrap();
        m.set_u16(CLOCK + 2, 30).unwrap();
        m.set_u32(SECONDS, 0x3d08_8889).unwrap();
        m.set_u32(ONE, 1.0f32.to_bits()).unwrap();
        m
    }

    fn call(m: &mut FlatMemory, evaluate: u32, arguments: &[u32]) -> u32 {
        let arguments: Vec<Cell> = arguments.iter().map(|&a| Cell(a)).collect();
        let index = METHODS.binary_search_by_key(&evaluate, |m| m.0).unwrap();
        (METHODS[index].2)(m, &arguments).unwrap().0
    }

    fn state(m: &FlatMemory) -> [u8; 4] {
        [0, 1, 2, 3].map(|i| m.u8(STATE + i).unwrap())
    }

    #[test]
    fn the_table_is_in_address_order() {
        assert!(METHODS.windows(2).all(|p| p[0].0 < p[1].0));
        assert_eq!(evaluators().count(), 7);
    }

    #[test]
    fn object_function_writes_only_the_selected_slot_and_keeps_unordered_bits() {
        let mut m = world();
        m.set_u32(OBJECT_GLOBALS, BODY).unwrap();
        let one = 1.0f32.to_bits();
        for (index, input) in [0x8000_0000, 0x7f80_1234, 0xff80_0000, 0x7f80_0000]
            .into_iter()
            .enumerate()
        {
            call(&mut m, 0x002a_16b0, &[index as u32, input]);
        }
        for index in [4, 0x10000, 0x8000_0000, NONE] {
            call(&mut m, 0x002a_16b0, &[index, one]);
        }
        assert_eq!(
            [0, 1, 2, 3, 4].map(|i| m.u32(BODY + 0x70 + 4 * i).unwrap()),
            [0x8000_0000, 0x7f80_1234, 0, one, 0]
        );
    }

    #[test]
    fn emotions_pick_the_first_name_and_blend_unknown_names_to_zero() {
        let mut m = world();
        let state = BODY + 0x200;
        m.set_u32(EMOTION_NAMES + 4, 42).unwrap();
        m.set_u32(EMOTION_NAMES + 48, 42).unwrap();
        m.set_u32(state + 0x5c, 0x0000_ffff).unwrap();
        m.set_u32(state + 0x64, u32::MAX).unwrap();
        call(&mut m, 0x002a_3bd0, &[0, 42]);
        assert_eq!(m.u16(state + 0x6c).unwrap(), 1);
        assert_eq!(m.u32(state + 0x68).unwrap(), 1.0f32.to_bits());
        assert_eq!(m.u32(state + 0x60).unwrap(), (1.0f32 / 30.0).to_bits());
        assert_eq!(m.u32(state + 0x64).unwrap(), 0);
        call(&mut m, 0x002a_3bd0, &[0, 43]);
        assert_eq!(m.u16(state + 0x6c).unwrap(), u16::MAX);
        assert_eq!(m.u32(state + 0x68).unwrap(), 0);
        m.set_u32(state + 0x5c, 0xffff_0000).unwrap();
        call(&mut m, 0x002a_3bd0, &[0, 42]);
        assert_eq!(m.u16(state + 0x6c).unwrap(), u16::MAX);
    }

    #[test]
    fn a_weapon_blend_starts_restarts_and_clears() {
        let mut m = world();
        call(&mut m, 0x002a_4440, &[0, 30]);
        assert_eq!(state(&m), [1, 29, 0, 1]);
        // The same blend again changes nothing.
        m.set_u8(STATE, 9).unwrap();
        call(&mut m, 0x002a_4440, &[0, 30]);
        assert_eq!(state(&m), [9, 29, 0, 1]);
        // Turning round carries the fraction over.
        call(&mut m, 0x002a_4490, &[0, 60]);
        assert_eq!(state(&m), [18, 59, 0, 0]);
        call(&mut m, 0x002a_4490, &[0, 1]);
        assert_eq!(state(&m), [0, 0, 0, 0]);
    }

    #[test]
    fn no_object_writes_nothing() {
        let mut m = FlatMemory::new(0x0040_0000, 0x1000);
        for (evaluate, ..) in METHODS {
            assert_eq!(call(&mut m, *evaluate, &[NONE, 30]), 0);
        }
    }
}
