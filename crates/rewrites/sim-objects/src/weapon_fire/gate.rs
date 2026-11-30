//! The barrel's firing gate `102100` as a typed kernel
//! (docs/rewrites/sim-bridge/lifted-to-rust-map.md, "Weapon update callees"), read at
//! its address with `h2 disasm`.
//!
//! `102100 (eax: barrel; stack: object, first, second) -> al`; `ret 0c`.
//! The barrel's period is the definition record's `+4` and `+8` blended by
//! the block's float `+10`; the rate over it, scaled by the definition's
//! `+258` cooling and the body's heat `+184`, is `x`. Whether the barrel
//! may go on this tick (`al`) turns on its record's flags (`+0` bits 9, 10),
//! the other barrel's state, the block's counter, and the record's two
//! round limits (`+1c`, `+1e`), which set `first` and `second` (bytes the
//! caller passes). A weapon held in one of its holder's hands with its twin
//! in the other, the twin's barrel mid-fire, ends it; a period under one
//! tick adds `1 / x` to the block's float `+24` (the block is `0x34` bytes
//! at `+1a4`, its record `0xec` bytes at `[def + 2d4]`).

use guest_layout::Datum;

use super::NONE;
use crate::damage::guest::{GuestMem, ONE, SMALL};

/// `[510c54]`: the clock record; its word `+2` is the tick rate.
pub const CLOCK: u32 = 0x0051_0c54;

fn sext16(v: u32) -> i32 {
    i32::from(v as u16 as i16)
}

fn hand<H: GuestMem + ?Sized>(h: &H, body: u32, at: u32) -> u32 {
    let slot = i32::from(h.read_u8(body.wrapping_add(at)) as i8);
    if slot == -1 { NONE } else { h.read_u32(body.wrapping_add((slot as u32).wrapping_mul(4)).wrapping_add(0x218)) }
}

/// `102100`.
pub fn gate<H: GuestMem + ?Sized>(h: &mut H, barrel: u32, object: u32, first: u32, second: u32) -> u8 {
    let index = sext16(barrel) as u32;
    let body = h.body(Datum(object));
    let def = h.definition(h.read_u32(body));
    let rec = h.read_u32(def.wrapping_add(0x2d4)).wrapping_add(index.wrapping_mul(0xec));
    let at = body.wrapping_add(index.wrapping_mul(0x34));
    let block = at.wrapping_add(0x1a4);
    let flags = h.read_u32(rec);
    let (one, small) = (h.f32_at(ONE), h.f32_at(SMALL));
    let period = (h.f32_at(rec.wrapping_add(8)) - h.f32_at(rec.wrapping_add(4))) * h.f32_at(at.wrapping_add(0x1b4)) + h.f32_at(rec.wrapping_add(4));
    let mut x = if period > small { f32::from(h.read_u16(h.read_u32(CLOCK).wrapping_add(2)) as i16) / period } else { 0.0 };
    let cooling = h.f32_at(def.wrapping_add(0x258));
    if cooling > 0.0 {
        x = (h.f32_at(body.wrapping_add(0x184)) * cooling + one) * x;
    }
    let (mut ok, mut other_busy) = (0u8, 0u8);
    let bit9 = (flags >> 9) & 1 != 0;
    let skip = if (bit9 || (flags >> 10) & 1 != 0) && (h.read_u32(def.wrapping_add(0x2d0)) as i32) > 1 {
        let twin = body.wrapping_add(u32::from(barrel as u16 == 0).wrapping_mul(0x34)).wrapping_add(0x1a4);
        let state = h.read_u8(twin.wrapping_add(1));
        if state == 1 && bit9 {
            other_busy = state;
        }
        ((state == 3 || state == 2) && (flags >> 10) & 1 != 0) || other_busy != 0
    } else {
        false
    };
    if !skip && (h.read_u16(at.wrapping_add(0x1aa)) == 0 || f32::from(h.read_u8(block) as i8) + one >= x) {
        ok = 1;
    }
    let count = i32::from(h.read_u16(at.wrapping_add(0x1aa)));
    let (low, high) = (sext16(u32::from(h.read_u16(rec.wrapping_add(0x1c)))), sext16(u32::from(h.read_u16(rec.wrapping_add(0x1e)))));
    let (has_low, has_high) = (h.read_u16(rec.wrapping_add(0x1c)) != 0, h.read_u16(rec.wrapping_add(0x1e)) != 0);
    if has_low && count < low {
        h.write_u8(first, 0);
        h.write_u8(second, 0);
    } else if has_high && count >= high {
        h.write_u8(first, 0);
        ok = 0;
        h.write_u8(second, 1);
    } else {
        h.write_u8(first, 1);
        h.write_u8(second, 0);
    }
    if h.read_u8(at.wrapping_add(0x1a8)) & 0x40 != 0 {
        h.write_u8(second, 1);
        return 0;
    }
    if ok == 0 {
        return 0;
    }
    if h.read_u8(body.wrapping_add(0x12c)) & 1 != 0 {
        let holder = h.read_u32(body.wrapping_add(0x154));
        if holder != NONE {
            let hb = h.body(Datum(holder));
            let (right, left) = (hand(h, hb, 0x212), hand(h, hb, 0x213));
            let mut twin = NONE;
            if object == right {
                twin = left;
            }
            if object == left {
                twin = right;
            }
            if twin != NONE {
                let tb = h.body(Datum(twin));
                let same = h.read_u32(tb) == h.read_u32(body);
                let off = index.wrapping_mul(0x34);
                if same && h.read_u8(tb.wrapping_add(off).wrapping_add(0x1a5)) == 1 && h.read_u8(tb.wrapping_add(off).wrapping_add(0x1a4)) == 0 {
                    return 0;
                }
            }
        }
    }
    if one > x && x > small {
        let counter = block.wrapping_add(0x24);
        h.put_f32(counter, one / x + h.f32_at(counter));
    }
    ok
}
