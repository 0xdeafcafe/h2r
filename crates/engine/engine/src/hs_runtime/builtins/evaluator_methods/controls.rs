//! Named commands for the script queue, tick rate, HUD and screen effects.
use super::{CONTROL, Cell, GuestMemory, MemFault, ONE, SCREEN_EFFECTS, TIME, X87, fault, sse};
use crate::hs_runtime::{GAME_GLOBALS, ai};

const COMMAND_SCRIPTS: u32 = 0x0050_2408;
const PLAYER_EFFECTS: u32 = 0x0051_ebf4;
const HUD_FLAGS: u32 = 0x0051_0c98;
const CONTROL_BLOCK: u32 = 0x004e_8c20;
const PLAYERS: u32 = 0x004e_8c24;
const HUD: u32 = 0x0051_e9c0;
const FRAME_TIME: u32 = 0x0048_58a0;
const MIN_SCALE: u32 = 0x0045_dc5c;
const MAX_SCALE: u32 = 0x0045_dbf0;
const DIVISOR_FLOOR: u32 = 0x0045_dc7c;

/// `0x002767f0`: count pending scripts on one actor or squad member.
/// The running script lives at +0x85c and is excluded.
pub(super) fn number_queued(m: &mut dyn GuestMemory, a: &[Cell]) -> Result<Cell, MemFault> {
    let actor = ai::actor_handle(m, a[0].0)?;
    if actor == ai::NONE {
        return Ok(Cell::ZERO);
    }
    let body = ai::row(m, ai::ACTORS, actor, ai::ACTOR)?;
    let mut next = m.u32(body.wrapping_add(0x858))?;
    if next == ai::NONE {
        return Ok(Cell::ZERO);
    }
    let data = m.u32(m.u32(COMMAND_SCRIPTS)?.wrapping_add(0x44))?;
    let mut count = 0u16;
    for _ in 0..ai::LIMIT {
        let script = data.wrapping_add((next & 0xffff) * 0xd4);
        next = m.u32(script.wrapping_add(0x3c))?;
        count = count.wrapping_add(1);
        if next == ai::NONE {
            break;
        }
    }
    Ok(Cell(u32::from(count)))
}

fn clamp(bits: u32, low: u32, high: u32) -> Result<u32, MemFault> {
    let mut sse = sse();
    Ok(if sse.above(low, bits).map_err(fault)? {
        low
    } else if sse.above(bits, high).map_err(fault)? {
        high
    } else {
        bits
    })
}

/// `0x00146860` sets the tick rate from the first scale for a transition
/// and from the second for an immediate change. Only the transition sets
/// the four blend fields. The guest rounds the tick rate before both divides.
pub(super) fn set_rate_scale(m: &mut dyn GuestMemory, a: &[Cell]) -> Result<Cell, MemFault> {
    let low = m.u32(MIN_SCALE)?;
    let high = m.u32(MAX_SCALE)?;
    let from = clamp(a[0].0, low, high)?;
    let to = clamp(a[1].0, low, high)?;
    let duration = a[2].0;
    let mut sse = sse();
    let transition = sse.above(duration, 0).map_err(fault)?;
    let base_rate = m.u32(GAME_GLOBALS)?.wrapping_add(0xe);
    let transition_time = if transition {
        let time = m.u32(TIME)?;
        m.set_u32(time.wrapping_add(0x20), to)?;
        m.set_u32(time.wrapping_add(0x14), 0)?;
        m.set_u32(time.wrapping_add(0x18), duration)?;
        m.set_u32(time.wrapping_add(0x1c), from)?;
        Some(time)
    } else {
        None
    };
    let floor = m.u32(DIVISOR_FLOOR)?;
    let scale = if transition { from } else { to };
    let divisor = if sse.above(scale, floor).map_err(fault)? {
        scale
    } else {
        floor
    };
    let rate = sse
        .int(i32::from(m.u16(base_rate)? as i16))
        .map_err(fault)?;
    let scaled = sse.div(rate, divisor).map_err(fault)?;
    let mut x87 = X87::new(CONTROL);
    x87.fld(scaled).map_err(fault)?;
    let ticks = x87.fistp_m32().map_err(fault)?;
    let time = match transition_time {
        Some(time) => time,
        None => m.u32(TIME)?,
    };
    let rounded = sse.int(ticks).map_err(fault)?;
    let seconds = sse.div(m.u32(ONE)?, rounded).map_err(fault)?;
    m.set_u32(time.wrapping_add(4), seconds)?;
    m.set_u16(time.wrapping_add(2), ticks as u16)?;
    let rate = sse
        .int(i32::from(m.u16(base_rate)? as i16))
        .map_err(fault)?;
    m.set_u32(
        time.wrapping_add(0xc),
        sse.div(rate, rounded).map_err(fault)?,
    )?;
    Ok(Cell::ZERO)
}

/// A scale belongs to the active effect with precisely this string ID.
pub(super) fn set_effect_scale(m: &mut dyn GuestMemory, a: &[Cell]) -> Result<Cell, MemFault> {
    let effects = m.u32(PLAYER_EFFECTS)?;
    if m.u8(effects.wrapping_add(0x14))? != 0 && m.u32(effects.wrapping_add(0x20))? == a[0].0 {
        m.set_u32(effects.wrapping_add(0x24), a[1].0)?;
    }
    Ok(Cell::ZERO)
}

pub(super) fn show_hud_messages(m: &mut dyn GuestMemory, a: &[Cell]) -> Result<Cell, MemFault> {
    let messages = m.u32(HUD_FLAGS)?.wrapping_add(2);
    let flag = a[0].0 as u8;
    m.set_u8(messages, flag)?;
    Ok(Cell(u32::from(flag)))
}

/// `0x001e78b0`: set the crouch prompt bit for each local player with
/// a screen. Controller slots and split-screen indices need not match.
pub(super) fn activate_crouch(m: &mut dyn GuestMemory, _: &[Cell]) -> Result<Cell, MemFault> {
    let handles = m.u32(CONTROL_BLOCK)?.wrapping_add(0xc);
    let mut tables = None;
    for slot in 0..4 {
        let player = m.u32(handles.wrapping_add(slot * 4))?;
        if player == ai::NONE {
            continue;
        }
        let (players, hud) = match tables {
            Some(pair) => pair,
            None => {
                let pair = (m.u32(PLAYERS)?, m.u32(HUD)?);
                tables = Some(pair);
                pair
            }
        };
        let data = m.u32(players.wrapping_add(0x44))?;
        let row = data.wrapping_add((player & 0xffff) * 0x21c);
        let screen = i32::from(m.u16(row.wrapping_add(0x28))? as i16);
        if screen != -1 {
            let at = hud.wrapping_add((screen * 0x1b0 + 0x194) as u32);
            let flags = m.u8(at)?;
            m.set_u8(at, flags | 2)?;
        }
    }
    Ok(Cell::ZERO)
}

pub(super) fn screen_value(m: &mut dyn GuestMemory, a: &[Cell]) -> Result<Cell, MemFault> {
    let block = m.u32(SCREEN_EFFECTS)?;
    let slot = a[0].0 & 0xffff;
    if block != 0 && slot < 4 {
        m.set_u32(block.wrapping_add(0x180 + 4 * slot), a[1].0)?;
    }
    Ok(Cell::ZERO)
}

fn frame_time(m: &dyn GuestMemory) -> Result<u64, MemFault> {
    let mut bytes = [0; 8];
    m.read(FRAME_TIME, &mut bytes)?;
    Ok(u64::from_le_bytes(bytes))
}

/// `0x002ab2f0`: add the duration to the unrounded double that the
/// non-popping start-time store left on the x87 stack.
pub(super) fn crossfade(m: &mut dyn GuestMemory, a: &[Cell]) -> Result<Cell, MemFault> {
    let block = m.u32(SCREEN_EFFECTS)?;
    if block != 0 {
        let mut x87 = X87::new(CONTROL);
        x87.fld_m64(frame_time(m)?).map_err(fault)?;
        m.set_u8(block.wrapping_add(0x170), 1)?;
        m.set_u32(block.wrapping_add(0x178), x87.fst_m32().map_err(fault)?)?;
        m.set_u32(block.wrapping_add(0x174), a[1].0)?;
        x87.fadd_m(a[0].0).map_err(fault)?;
        m.set_u32(block.wrapping_add(0x17c), x87.fstp_m32().map_err(fault)?)?;
    }
    Ok(Cell::ZERO)
}

/// `0x002ab450` reloads the double when it adds it to the duration.
pub(super) fn attenuation(m: &mut dyn GuestMemory, a: &[Cell]) -> Result<Cell, MemFault> {
    let block = m.u32(SCREEN_EFFECTS)?;
    if block != 0 {
        let mut x87 = X87::new(CONTROL);
        x87.fld_m64(frame_time(m)?).map_err(fault)?;
        m.set_u8(block.wrapping_add(0x198), 1)?;
        m.set_u32(block.wrapping_add(0x1a4), x87.fstp_m32().map_err(fault)?)?;
        m.set_u32(block.wrapping_add(0x19c), a[0].0)?;
        x87.fld(a[2].0).map_err(fault)?;
        m.set_u32(block.wrapping_add(0x1a0), a[1].0)?;
        x87.fld_m64(frame_time(m)?).map_err(fault)?;
        x87.arith_reg(x87::abi::arith_op::ADD, 1, 0, true)
            .map_err(fault)?;
        m.set_u32(block.wrapping_add(0x1a8), x87.fstp_m32().map_err(fault)?)?;
    }
    Ok(Cell::ZERO)
}

pub(super) fn tint(m: &mut dyn GuestMemory, a: &[Cell]) -> Result<Cell, MemFault> {
    let block = m.u32(SCREEN_EFFECTS)?;
    if block != 0 {
        m.set_u8(block.wrapping_add(0x1b4), 1)?;
        // Each group of four arguments puts its fourth component first.
        for (offset, value) in [0x1bc, 0x1c0, 0x1c4, 0x1b8, 0x1cc, 0x1d0, 0x1d4, 0x1c8]
            .into_iter()
            .zip(a)
        {
            m.set_u32(block.wrapping_add(offset), value.0)?;
        }
    }
    Ok(Cell::ZERO)
}

pub(super) fn gamma_power(m: &mut dyn GuestMemory, a: &[Cell]) -> Result<Cell, MemFault> {
    let input = a[0].0;
    let value = if sse().above(0, input).map_err(fault)? {
        0
    } else {
        let ceiling = m.u32(MAX_SCALE)?;
        if sse().above(input, ceiling).map_err(fault)? {
            ceiling
        } else {
            input
        }
    };
    let block = m.u32(SCREEN_EFFECTS)?;
    m.set_u32(block.wrapping_add(0x3f8), value)?;
    Ok(Cell::ZERO)
}

#[cfg(test)]
mod tests {
    use super::super::tests::{BLOCK, CLOCK, VECTOR, call, world};
    use super::*;

    #[test]
    fn immediate_and_blended_rates_round_before_computing_tick_length() {
        let mut m = world();
        m.set_u32(GAME_GLOBALS, BLOCK).unwrap();
        m.set_u16(BLOCK + 0xe, 5).unwrap();
        for (addr, f) in [
            (MIN_SCALE, 0.2f32),
            (MAX_SCALE, 5.0),
            (DIVISOR_FLOOR, 0.01),
            (ONE, 1.0),
        ] {
            m.set_u32(addr, f.to_bits()).unwrap();
        }
        m.set_u32(CLOCK + 0x18, 123).unwrap();
        call(&mut m, 0x002a_95f0, &[0, 2.0f32.to_bits(), 0]);
        // 5/2 rounds to the even integer 2. The unset transition survives.
        assert_eq!(m.u16(CLOCK + 2).unwrap(), 2);
        assert_eq!(m.u32(CLOCK + 4).unwrap(), 0.5f32.to_bits());
        assert_eq!(m.u32(CLOCK + 0xc).unwrap(), 2.5f32.to_bits());
        assert_eq!(m.u32(CLOCK + 0x18).unwrap(), 123);
        call(
            &mut m,
            0x002a_95f0,
            &[0, 8.0f32.to_bits(), 1.0f32.to_bits()],
        );
        assert_eq!(m.u16(CLOCK + 2).unwrap(), 25);
        assert_eq!(m.u32(CLOCK + 0x1c).unwrap(), 0.2f32.to_bits());
        assert_eq!(m.u32(CLOCK + 0x20).unwrap(), 5.0f32.to_bits());
    }

    #[test]
    fn frame_time_is_still_double_precision_when_the_duration_is_added() {
        let mut m = world();
        let one = 1.0f32.to_bits();
        m.set_u32(SCREEN_EFFECTS, BLOCK).unwrap();
        m.write(FRAME_TIME, &16_777_217.0f64.to_le_bytes()).unwrap();
        call(&mut m, 0x002a_b2f0, &[one, 42]);
        call(&mut m, 0x002a_b450, &[11, 12, one]);
        for offset in [0x178, 0x1a4] {
            assert_eq!(m.u32(BLOCK + offset).unwrap(), 16_777_216.0f32.to_bits());
            assert_eq!(
                m.u32(BLOCK + offset + 4).unwrap(),
                16_777_218.0f32.to_bits()
            );
        }
        assert_eq!(m.u32(BLOCK + 0x174).unwrap(), 42);
        assert_eq!(m.u32(BLOCK + 0x19c).unwrap(), 11);
        assert_eq!(m.u32(BLOCK + 0x1a0).unwrap(), 12);
    }

    #[test]
    fn script_values_keep_their_retail_field_widths() {
        let mut m = world();
        m.set_u32(SCREEN_EFFECTS, BLOCK).unwrap();
        m.set_u32(HUD_FLAGS, VECTOR).unwrap();
        m.set_u32(PLAYER_EFFECTS, VECTOR).unwrap();
        assert_eq!(call(&mut m, 0x002a_a6a0, &[0xabcd_0180]), 0x80);
        assert_eq!(m.u8(VECTOR + 2).unwrap(), 0x80);
        m.set_u8(VECTOR + 0x14, 1).unwrap();
        m.set_u32(VECTOR + 0x20, 0x1234).unwrap();
        call(&mut m, 0x002a_a430, &[0x1234, 17]);
        call(&mut m, 0x002a_a430, &[0x1000_1234, 19]);
        assert_eq!(m.u32(VECTOR + 0x24).unwrap(), 17);
        call(&mut m, 0x002a_b140, &[0xabcd_0003, 42]);
        assert_eq!(m.u32(BLOCK + 0x18c).unwrap(), 42);
        call(&mut m, 0x002a_b540, &[1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(
            [0, 1, 2, 3, 4, 5, 6, 7].map(|i| m.u32(BLOCK + 0x1b8 + 4 * i).unwrap()),
            [4, 1, 2, 3, 8, 5, 6, 7]
        );
        m.set_u32(MAX_SCALE, 5.0f32.to_bits()).unwrap();
        for input in [0x8000_0000, 0x7f80_1234] {
            call(&mut m, 0x002a_c450, &[input]);
            assert_eq!(m.u32(BLOCK + 0x3f8).unwrap(), input);
        }
    }
}
