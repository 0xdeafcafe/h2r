//! The barrel fire's small callees as typed kernels
//! (docs/rewrites/sim-bridge/lifted-to-rust-map.md, "Weapon fire"), each read at its
//! address with `h2 disasm`.
//!
//! | Entry | In | Out |
//! |---|---|---|
//! | `101f20` | `eax` weapon | `eax` the holder handle, or none |
//! | `101fb0` | `eax` weapon | `eax` the owner, the parent, or none |
//! | `101690` | stack: weapon; `ret 4` | `al` the weapon is in its unit's hands |
//! | `106400` | `eax` weapon; stack: strict byte; `ret 4` | `eax` the entry-shape test, over the tag slot |
//! | `106320` | `edi` record (unit, seat) | `al` the unit may fire from the seat |
//! | `d1490` | `eax` unit, `esi` weapon | `xmm0` the unit's charge fraction for the weapon, 0 to 1 |
//!
//! `101690` and `106320` leave the rest of `eax` as their last callee or
//! shifted flag word left it; no caller reads above `al`, so those kernels
//! answer the byte (the differential masks the rest).

use guest_layout::Datum;
use guest_layout::entry::GuestCall;

use super::{NONE, addr, body};
use crate::callout::{Callout, bit};
use crate::damage::guest::{GuestMem, ONE, unit_kind};

/// The clock record's pointer; its `f32` `+4` is the seconds per tick.
pub const CLOCK: u32 = 0x0051_0c54;
/// `[45df2c]`: the charge scale.
pub const CHARGE_SCALE: u32 = 0x0045_df2c;

/// `101f20 (eax: weapon) -> eax`: the holder handle while flags `+12c` bit 0
/// is set.
pub fn held_by<H: GuestMem + ?Sized>(h: &H, weapon: Datum) -> u32 {
    let b = h.body(weapon);
    if h.read_u8(b.wrapping_add(body::FLAGS)) & 1 != 0 { h.read_u32(b.wrapping_add(body::HOLDER)) } else { NONE }
}

/// `101fb0 (eax: weapon) -> eax`. The parent is looked up with types 3
/// (`badc0`); a parent whose definition `+bc` bit 26 is set and whose own
/// parent is a biped or vehicle answers that grandparent's `+24c` (the
/// grandparent itself when that is none); otherwise the parent's `+24c`
/// (the parent handle when none).
pub async fn owner<H: Callout>(h: &mut H, weapon: Datum) -> u32 {
    let b = h.body(weapon);
    let parent = h.read_u32(b.wrapping_add(body::PARENT));
    if parent == NONE {
        return NONE;
    }
    let o = h.call("weapon owner lookup badc0", GuestCall::new(addr::GET_TYPED).eax(parent).args([3])).await.eax;
    if o == 0 {
        return NONE;
    }
    let def = h.definition(h.read_u32(o.wrapping_add(body::TAG)));
    if bit(h.read_u32(def.wrapping_add(0xbc)), 26) {
        let p = h.read_u32(o.wrapping_add(body::PARENT));
        if p != NONE && unit_kind(h.read_u8(h.header(Datum(p)).wrapping_add(3))) {
            let c = h.read_u32(h.body(Datum(p)).wrapping_add(body::OWNER));
            return if c == NONE { p } else { c };
        }
    }
    let c = h.read_u32(o.wrapping_add(body::OWNER));
    if c == NONE { parent } else { c }
}

/// `101690 (stack: weapon) -> al`; `ret 4`: the weapon's parent is a biped
/// or vehicle that can act (`cd660`) and has the weapon in slot `+212` or
/// `+213` (`cbd50`, which gets the sign-extended slot byte in `cx` over the
/// body address's high half in `ecx`).
pub async fn in_hands<H: Callout>(h: &mut H, weapon: Datum) -> bool {
    let b = h.body(weapon);
    let parent = h.read_u32(b.wrapping_add(body::PARENT));
    if parent == NONE {
        return false;
    }
    if !unit_kind(h.read_u8(h.body(Datum(parent)).wrapping_add(body::TYPE))) {
        return false;
    }
    if h.call("weapon in hands cd660", GuestCall::new(addr::UNIT_CAN_ACT).eax(parent)).await.eax & 0xff == 0 {
        return false;
    }
    // Retail reads the parent again.
    let parent = h.read_u32(b.wrapping_add(body::PARENT));
    let unit = h.body(Datum(parent));
    for at in [0x212, 0x213] {
        let slot = h.read_u8(unit.wrapping_add(at)) as i8 as i16 as u16;
        let ecx = (unit & 0xffff_0000) | u32::from(slot);
        let got = h.call("weapon in hands cbd50", GuestCall::new(addr::UNIT_SLOT_WEAPON).eax(parent).ecx(ecx)).await.eax;
        if got == weapon.raw() {
            return true;
        }
    }
    false
}

/// `106400 (eax: weapon; stack: strict) -> eax`; `ret 4`. `eax` is the tag
/// slot shifted left 4 with its low byte replaced by the answer.
pub fn entry_shape<H: GuestMem + ?Sized>(h: &H, weapon: Datum, strict: u8) -> u32 {
    let b = h.body(weapon);
    let tag = h.read_u32(b.wrapping_add(body::TAG));
    let def = h.definition(tag);
    let high = ((tag & 0xffff) << 4) & !0xff;
    if (h.read_u32(def.wrapping_add(0x2c8)) as i32) <= 0 {
        return high;
    }
    let block = h.read_u32(def.wrapping_add(0x2cc));
    if strict == 0 && h.read_u8(b.wrapping_add(body::TRIGGER_STATE)) != 2 {
        return high;
    }
    let ok = h.read_u16(block.wrapping_add(6)) == 2 && h.read_u16(block.wrapping_add(0x18)) == 1;
    high | u32::from(ok)
}

/// `106320 (edi: record) -> al`. The record's unit (looked up with every
/// type) is alive when its floats `+f0` and `+e8` are above zero; a biped
/// (type 0) whose definition flags `+240` have bit 1 (and is alive) or bit 2
/// answers yes; otherwise the seat the record's index names in the unit
/// definition's seat tag (`+38`, count `+68`, block `+6c` of `1c` bytes)
/// answers yes when its flags `+14` have bit 1 (and alive) or bit 4.
pub async fn seat_test<H: Callout>(h: &mut H, record: u32) -> bool {
    let handle = h.read_u32(record);
    if handle == NONE {
        return false;
    }
    let unit = h.call("weapon seat lookup badc0", GuestCall::new(addr::GET_TYPED).eax(handle).args([NONE])).await.eax;
    if unit == 0 {
        return false;
    }
    let alive = h.f32_at(unit.wrapping_add(0xf0)) > 0.0 && h.f32_at(unit.wrapping_add(0xe8)) > 0.0;
    let def = h.definition(h.read_u32(unit.wrapping_add(body::TAG)));
    let mut found = false;
    if h.read_u8(unit.wrapping_add(body::TYPE)) & 31 == 0 {
        let flags = h.read_u32(def.wrapping_add(0x240));
        found = (flags & 2 != 0 && alive) || flags & 4 != 0;
    }
    let seat_tag = h.read_u32(def.wrapping_add(0x38));
    let index = h.read_u32(record.wrapping_add(4));
    if seat_tag != NONE && index != NONE {
        let seat = h.definition(seat_tag);
        if (index as i32) < h.read_u32(seat.wrapping_add(0x68)) as i32 {
            let block = h.read_u32(seat.wrapping_add(0x6c));
            let flags = h.read_u32(block.wrapping_add(index.wrapping_mul(0x1c)).wrapping_add(0x14));
            if (flags & 2 != 0 && alive) || flags & 0x10 != 0 {
                return true;
            }
        }
    }
    found
}

/// `d1490 (eax: unit, esi: weapon) -> xmm0`. The unit's byte `+1fb` (when
/// the weapon is its primary, the slot `+212` names it in `+218`) or `+1fa`
/// is a count of ticks; a zero count answers 0, else the count times the
/// clock's seconds per tick and the charge scale, clamped to 0..1. No unit or
/// no weapon answers 1.
pub fn charge<H: GuestMem + ?Sized>(h: &H, unit: u32, weapon: u32) -> f32 {
    let one = h.f32_at(ONE);
    if unit == NONE || weapon == NONE {
        return one;
    }
    let b = h.body(Datum(unit));
    let slot = h.read_u8(b.wrapping_add(0x212)) as i8 as i16;
    let primary = if slot == -1 { NONE } else { h.read_u32(b.wrapping_add(0x218).wrapping_add((i32::from(slot) as u32).wrapping_mul(4))) };
    let byte = h.read_u8(b.wrapping_add(if primary == weapon { 0x1fb } else { 0x1fa }));
    if byte == 0 {
        return 0.0;
    }
    let clock = h.read_u32(CLOCK);
    let x = f32::from(byte) * h.f32_at(clock.wrapping_add(4));
    let x = x * h.f32_at(CHARGE_SCALE);
    if 0.0 > x {
        0.0
    } else if x > one {
        one
    } else {
        x
    }
}
