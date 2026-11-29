//! The leaves `players_after` calls that call nothing still in the guest,
//! each the retail function's memory effects and result, read from
//! `h2 disasm` (docs/engine/notes/2026-11-28-players-phases-map.md).
//!
//! | Function | Rust | What it does |
//! |---|---|---|
//! | `b58c0 (entity, flags)` | [`entity_flags`] | on a host in network state 4, ORs `flags` into a replicated entity's queued update word |
//! | `153cd0 (player: eax)` | [`fade_clear`] | the player's slot record: `+0x80` and `+0x84` to 0.0 |
//! | `153bd0 (slot: ecx, x)` | [`fade`] | the slot's fade: both record fields to `x`, then the two screen effect blocks (`154d70`, `155240`) from a frame it builds |
//! | `1521d0 (player: eax)` | [`timers`] | the player's two `+0x198` word timers count down; the first reaching 0 calls `d0e00` on the unit |
//! | `d0e00 (unit: eax, x: xmm0)` | [`unit_fade`] | clears object flags `+0x134` bits 3 and 4, sets `+0x2b8` to `x * [0x45dc20]` and marks the unit's entity `0x800000` |
//! | `d6660 (data: edx, kind)` | [`damage_init`] | the damage data record: `0x88` bytes cleared and its defaults |
//! | `d66d0 (object, out)` | [`damage_owner`] | the damage owner: up the unit's driver chain, then the owner fields |
//!
//! Each reads its image constants where retail reads them. Returns are the
//! values the callers test; registers the callers drop are not kept.

use crate::players_phases::{PLAYER_SIZE, PLAYERS, object_of};
use guest_layout::memory::{GuestMemory, MemFault};

type M = dyn GuestMemory;
type R<T> = Result<T, MemFault>;

const NONE: u32 = u32::MAX;
/// The network globals: `+4` the session, `+8` its state.
const NETWORK: u32 = 0x004c_f77c;
/// The players' slot records, `0x88` bytes each.
pub const SLOT_RECORDS: u32 = 0x0050_2120;
/// The screen effect blocks, `0xa0` bytes per slot from `+0x30`.
const SCREEN: u32 = 0x0051_0c5c;
/// The game time globals: `+2` the tick rate (i16), `+4` the seconds per tick.
const TIME: u32 = 0x0051_0c54;
/// `1.0`.
const ONE: u32 = 0x0045_dbc0;
/// The `f64` `153bd0` scales the fade by.
const FADE_SCALE: u32 = 0x0045_ddb0;
/// The fade colour, a pointer to four dwords.
const FADE_COLOUR: u32 = 0x0046_86cc;
/// The screen effect kinds `154d70` accepts, a word each.
const EFFECT_KINDS: u32 = 0x0046_8cec;
/// The scale `d0e00` applies.
const UNIT_FADE_SCALE: u32 = 0x0045_dc20;
/// `d6660`'s defaults.
const DAMAGE_WORD: u32 = 0x0047_d8e0;
const DAMAGE_KIND: u32 = 0x0046_86c4;
/// `d66d0`'s owner for no object: a pointer to three dwords.
const NO_OWNER: u32 = 0x0046_7420;

fn at(p: u32, n: u32) -> u32 {
    p.wrapping_add(n)
}

fn player(m: &M, handle: u32) -> R<u32> {
    Ok(at(
        m.u32(at(m.u32(PLAYERS)?, 0x44))?,
        (handle & 0xffff).wrapping_mul(PLAYER_SIZE),
    ))
}

fn copy(m: &mut M, to: u32, from: u32, dwords: u32) -> R<()> {
    for i in 0..dwords {
        let v = m.u32(at(from, 4 * i))?;
        m.set_u32(at(to, 4 * i), v)?;
    }
    Ok(())
}

/// `cvttss2si`: the integer indefinite for NaN and out of range.
pub fn cvtt(v: f32) -> i32 {
    if v.is_nan() || v >= 2147483648.0 || v < -2147483648.0 {
        i32::MIN
    } else {
        v as i32
    }
}

/// `b58c0 (entity, flags)`, `ret 8`.
pub fn entity_flags(m: &mut M, entity: u32, flags: u32) -> R<()> {
    let net = m.u32(NETWORK)?;
    // `cmp 4; je`, `cmp 5; jne out`, then `cmp 3; je out`, `cmp 5; je out`.
    if m.u32(at(net, 8))? != 4 {
        return Ok(());
    }
    let session = m.u32(at(net, 4))?;
    let rows = m.u32(at(session, 0x20a4))?;
    let i = entity & 0x3ff;
    if m.u8(at(rows, i * 8 + 0x44))? & 4 == 0 {
        return Ok(());
    }
    let word = at(session, 0x2098 + (i << 5) + 0x20);
    let v = m.u32(word)? | flags;
    m.set_u32(word, v)
}

/// `153cd0 (player: eax)`.
pub fn fade_clear(m: &mut M, handle: u32) -> R<()> {
    let slot = m.u16(at(player(m, handle)?, 0x28))? as i16 as i32;
    if slot == -1 {
        return Ok(());
    }
    let record = at(m.u32(SLOT_RECORDS)?, (slot as u32).wrapping_mul(0x88));
    m.set_u32(at(record, 0x80), 0)?;
    m.set_u32(at(record, 0x84), 0)
}

/// `153bd0 (slot: ecx, x)`, `ret 4`. `frame` is `0x3c` bytes of scratch
/// for the frame the guest builds at its `esp`.
pub fn fade(m: &mut M, slot: u32, x: f32, frame: u32) -> R<()> {
    if slot == NONE {
        return Ok(());
    }
    let block = at(m.u32(SCREEN)?, slot.wrapping_mul(0xa0).wrapping_add(0x30));
    // `fld dword; fmul qword; fstp dword` under the 53-bit control word.
    let scaled = (x as f64
        * f64::from_bits(m.u32(FADE_SCALE)? as u64 | (m.u32(FADE_SCALE + 4)? as u64) << 32))
        as f32;
    let f = frame;
    for i in 0..15 {
        m.set_u32(at(f, 4 * i), 0)?;
    }
    m.set_f32(at(f, 8), scaled)?;
    let colour = m.u32(FADE_COLOUR)?;
    for i in 0..3 {
        let v = m.u32(at(colour, 4 * i))?;
        m.set_u32(at(f, 0x2c + 4 * i), v)?;
    }
    let last = m.u32(at(colour, 0xc))?;
    let record = at(m.u32(SLOT_RECORDS)?, slot.wrapping_mul(0x88));
    let one = m.u32(ONE)?;
    for off in [0, 0x14, 0x20] {
        m.set_u32(at(f, off), one)?;
    }
    m.set_f32(at(record, 0x80), x)?;
    m.set_f32(at(record, 0x84), x)?;
    m.set_u16(at(f, 0x1c), 1)?;
    m.set_u16(at(f, 0x1e), 2)?;
    m.set_f32(at(f, 0x28), x)?;
    m.set_u32(at(f, 0x38), last)?;
    screen_tint(m, block, at(f, 0x1c), x)?;
    screen_flash(m, block, f, x)
}

/// `154d70 (block: eax, effect: ecx, x)`, `ret 4`.
fn screen_tint(m: &mut M, block: u32, effect: u32, x: f32) -> R<()> {
    let time = m.u32(TIME)?;
    if m.u16(at(block, 0x1a))? as i16 > m.u16(at(effect, 2))? as i16 {
        let left = m.u16(at(block, 0x7e))? as i16 as f32 * m.f32(at(time, 4))?;
        if left > m.f32(at(effect, 4))? {
            return Ok(());
        }
    }
    let kind = m.u16(effect)? as i16 as i32 as u32;
    if m.u16(at(EFFECT_KINDS, kind.wrapping_mul(2)))? == 0 {
        return Ok(());
    }
    copy(m, at(block, 0x18), effect, 8)?;
    let v = m.u16(at(time, 2))? as i16 as f32 * m.f32(at(block, 0x1c))?;
    m.set_u16(at(block, 0x7e), cvtt(v) as u16)?;
    m.set_f32(at(block, 0x1c), v)?;
    let w = m.f32(at(block, 0x24))? * x;
    m.set_f32(at(block, 0x24), w)?;
    let b = m.u8(at(block, 0x88))?;
    m.set_u8(at(block, 0x88), b | 1)
}

/// `155240 (block: eax, effect: ecx, x)`, `ret 4`.
fn screen_flash(m: &mut M, block: u32, effect: u32, x: f32) -> R<()> {
    let time = m.u32(TIME)?;
    let left = m.f32(at(time, 4))? * m.u16(at(block, 0x82))? as i16 as f32;
    let first = m.f32(effect)?;
    let now = m.f32(at(block, 0x98))?;
    let take = if first > left || x > now {
        true
    } else if x < now || x.is_nan() || now.is_nan() {
        // `jb`: below or unordered.
        false
    } else {
        // `jbe` out: not above, or unordered.
        m.f32(effect)? > left
    };
    if !take {
        return Ok(());
    }
    copy(m, at(block, 0x50), effect, 7)?;
    m.set_f32(at(block, 0x98), x)?;
    let v = m.u16(at(time, 2))? as i16 as f32 * m.f32(at(block, 0x50))?;
    m.set_u16(at(block, 0x82), crate::players_before::fistp(v) as u16)?;
    let b = m.u8(at(block, 0x88))?;
    m.set_u8(at(block, 0x88), b | 4)
}

/// `1521d0 (player: eax)`.
pub fn timers(m: &mut M, handle: u32) -> R<()> {
    let x = m.f32(ONE)?;
    let p = player(m, handle)?;
    for k in 0..2u32 {
        let t = at(p, 0x198 + 2 * k);
        let w = m.u16(t)? as i16;
        if w > 0 {
            m.set_u16(t, (w - 1) as u16)?;
            if w == 1 && k == 0 {
                let unit = m.u32(at(player(m, handle)?, 0x2c))?;
                unit_fade(m, unit, x)?;
            }
        }
    }
    Ok(())
}

/// `d0e00 (unit: eax, x: xmm0)`.
pub fn unit_fade(m: &mut M, unit: u32, x: f32) -> R<()> {
    let v = x * m.f32(UNIT_FADE_SCALE)?;
    let o = object_of(m, unit)?;
    let flags = m.u32(at(o, 0x134))? & !8 & !0x10;
    m.set_u32(at(o, 0x134), flags)?;
    m.set_f32(at(o, 0x2b8), v)?;
    let entity = m.u32(at(object_of(m, unit)?, 0xd4))?;
    if entity != NONE {
        entity_flags(m, entity, 0x80_0000)?;
    }
    Ok(())
}

/// `d6660 (data: edx, kind)`, `ret 4`.
pub fn damage_init(m: &mut M, data: u32, kind: u32) -> R<()> {
    let one = m.u32(ONE)?;
    for i in 0..0x22 {
        m.set_u32(at(data, 4 * i), 0)?;
    }
    m.set_u32(data, kind)?;
    let w = m.u16(DAMAGE_WORD)?;
    m.set_u16(at(data, 0x7c), w)?;
    let k = m.u16(DAMAGE_KIND)?;
    for off in [0xc, 8, 0x14, 0x1c, 0x18] {
        m.set_u32(at(data, off), NONE)?;
    }
    for off in [0x10, 0x20, 0x7e] {
        m.set_u16(at(data, off), 0xffff)?;
    }
    m.set_u16(at(data, 0x22), k)?;
    for off in [0x54, 0x58, 0x5c] {
        m.set_u32(at(data, off), one)?;
    }
    m.set_u8(at(data, 0x84), 0)
}

/// `d66d0 (object, out)`, `ret 8`: a unit with a driver (`+0x248`) defers
/// to it; a unit with an owner (`+0x12c` or `+0x13c`) names itself with
/// that owner; anything else gives its own `+0xc4`, `+0xc8` and `+0xc2`.
pub fn damage_owner(m: &mut M, mut object: u32, out: u32) -> R<()> {
    loop {
        if object == NONE {
            let from = m.u32(NO_OWNER)?;
            return copy(m, out, from, 3);
        }
        let o = object_of(m, object)?;
        let kind = m.u8(at(o, 0xaa))? as u32;
        if (1u32 << (kind & 31)) & 3 != 0 {
            let driver = m.u32(at(o, 0x248))?;
            if driver != NONE {
                object = driver;
                continue;
            }
            if m.u32(at(o, 0x12c))? != NONE || m.u32(at(o, 0x13c))? != NONE {
                m.set_u32(at(out, 4), object)?;
                let v = m.u32(at(o, 0x13c))?;
                m.set_u32(out, v)?;
                let w = m.u16(at(o, 0x138))?;
                return m.set_u16(at(out, 8), w);
            }
        }
        let v = m.u32(at(o, 0xc8))?;
        m.set_u32(at(out, 4), v)?;
        let v = m.u32(at(o, 0xc4))?;
        m.set_u32(out, v)?;
        let w = m.u16(at(o, 0xc2))?;
        return m.set_u16(at(out, 8), w);
    }
}

#[cfg(test)]
mod tests;
