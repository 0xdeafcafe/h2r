//! The magazine slot tick `fdd50` as a typed kernel
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Weapon update callees"), read at
//! its address with `h2 disasm`.
//!
//! `fdd50 (stack: object, magazine) -> al`; `ret 8`. A slot record is `+224
//! + 0x10 * magazine` (word `+0` the state, `+2` and `+0xc` countdowns, `+8`
//! the rounds, `+0xa` the fraction counter); its definition record is `+2c4`
//! of the definition, `0x5c` bytes (`+4` the reload rate, `+0xa` the limit).
//! The reload adds the rate over the tick rate to the rounds, the countdowns
//! step down, and the state (1 to 3 refill, 5 begin, 6 install) runs its
//! writer. `al` is whether anything changed. The tick rate word is a divisor:
//! zero is a named panic (retail's `idiv` faults).
//!
//! The refill's two last steps are kernels here too, and the tick calls
//! them as Rust: the holder's notice `fdc70` ([`notice`]) and the refill's
//! end `102c60` ([`finish`]). Their guest callees are the typed unit
//! action `e68c0`, the feedback `105fa0` and the slot installer `105a80`,
//! each reached through its hook.

use guest_layout::Datum;
use guest_layout::entry::GuestCall;

use super::NONE;
use crate::callout::Callout;
use crate::damage::guest::GuestMem;

/// The entry's pushes and locals down to the lowest `esp`.
pub const FRAME: u32 = 0x1c;
/// `[510c54]`: the clock record; its word `+2` is the tick rate.
pub const CLOCK: u32 = 0x0051_0c54;
/// `(eax: object)`, marks the object's data changed.
pub const MARK: u32 = 0x000a_7cd0;
/// `(ecx: action; stack: unit); ret 4`, the unit's action request (typed, `BIPED_ACTION`).
pub const UNIT_ACTION: u32 = 0x000e_68c0;
/// `(ebx: object; stack: code); ret 4`, the feedback (typed, `WEAPON_FEEDBACK`).
pub const FEEDBACK: u32 = 0x0010_5fa0;
/// `(stack: object); ret 4` with `edi` the magazine, the slot's fill (typed, `WEAPON_MAGAZINE_FILL`).
pub const FILL: u32 = 0x0010_2b90;
/// `(stack: magazine); ret 4` with `edi` the object, the slot's begin (typed, `WEAPON_MAGAZINE_BEGIN`).
pub const BEGIN: u32 = 0x0010_2cc0;
/// `(eax: selector; stack: object, slot); ret 8`, the slot installer (typed, `WEAPON_SLOT_INSTALL`).
pub const INSTALL: u32 = 0x0010_5a80;
/// `(eax: magazine; stack: object, skip); ret 8`, the rounds total (typed, `WEAPON_AMMO_TOTAL`).
pub const TOTAL: u32 = 0x0010_08f0;
/// `(stack: object, barrel, deferred) -> al; ret 0c`, the barrel start (typed, `WEAPON_START`).
pub const START: u32 = 0x0010_2540;

fn s16(h: &(impl GuestMem + ?Sized), at: u32) -> i16 {
    h.read_u16(at) as i16
}

/// The weapon a unit holds in the hand whose index byte is at `unit + at`
/// (`+212` or `+213`, `movsx`; `0xff` is none): its handle at `+218` by the
/// index.
fn in_hand(h: &(impl GuestMem + ?Sized), unit: u32, at: u32) -> u32 {
    let index = h.read_u8(unit.wrapping_add(at)) as i8;
    if index == -1 {
        return NONE;
    }
    h.read_u32(unit.wrapping_add((i32::from(index) as u32).wrapping_mul(4)).wrapping_add(0x218))
}

/// `fdc70 (stack: object, magazine) -> al`; `ret 8`: a held weapon's
/// magazine change, told to its holder. Without a holder (`+12c` bit 0
/// clear, or `+154` none), when neither of the holder's hands holds the
/// weapon, or for a magazine past 1 (its low word), nothing is called and
/// `eax` is the body's address with `al` 0. Otherwise the holder's action
/// `e68c0` takes code 0 (magazine 0) or 1 (magazine 1) for the first hand,
/// 10 or 11 for the second, and `eax` is its answer.
pub async fn notice<H: Callout>(h: &mut H, object: u32, magazine: u32) -> u32 {
    let body = h.body(Datum(object));
    let holder = if h.read_u8(body.wrapping_add(0x12c)) & 1 != 0 { h.read_u32(body.wrapping_add(0x154)) } else { NONE };
    let none = body & 0xffff_ff00;
    if holder == NONE {
        return none;
    }
    let unit = h.body(Datum(holder));
    let first = object == in_hand(h, unit, 0x212);
    let second = in_hand(h, unit, 0x213);
    if !first && object != second {
        return none;
    }
    let code = match magazine as u16 {
        0 => if first { 0 } else { 10 },
        1 => if first { 1 } else { 11 },
        _ => return none,
    };
    let call = GuestCall::new(UNIT_ACTION).ecx(code).args([holder]);
    h.call("magazine notice action e68c0", call).await.eax
}

/// `102c60 (eax: object, esi: magazine; stack: flag byte) -> eax`; `ret 4`:
/// the refill's end. The feedback `105fa0` takes code 0 when the flag is
/// set; otherwise 12 for slot state 3, none for state 4 and 0 for the rest
/// (the slot `+224 + 0x10 * magazine`, the index its low word). Then the
/// slot installer `105a80` takes selector 5; `eax` is its answer.
pub async fn finish<H: Callout>(h: &mut H, object: u32, magazine: u32, flag: u8) -> u32 {
    let body = h.body(Datum(object));
    let slot = body.wrapping_add((i32::from(magazine as u16 as i16) as u32) << 4).wrapping_add(0x224);
    let code = if flag != 0 {
        Some(0)
    } else {
        match h.read_u16(slot) {
            3 => Some(0xc),
            4 => None,
            _ => Some(0),
        }
    };
    // 102c71..89 replaces the low byte of the signed slot offset with
    // the flag. 102ca7 retains ecx across the optional feedback call.
    let slot = (((i32::from(magazine as i16) as u32) << 4) & !0xff) | u32::from(flag);
    let ecx = if let Some(code) = code {
        h.call("magazine finish feedback 105fa0", GuestCall::new(FEEDBACK).ecx(slot).ebx(object).args([code])).await.ecx
    } else {
        slot
    };
    h.call("magazine finish slot 105a80", GuestCall::new(INSTALL).eax(5).ecx(ecx).args([object, magazine])).await.eax
}

/// `fdd50`.
pub async fn tick<H: Callout>(h: &mut H, entry_esp: u32, object: u32, index: u32) -> u8 {
    h.enter(entry_esp.wrapping_sub(FRAME));
    let body = h.body(Datum(object));
    let r = body.wrapping_add(index << 4).wrapping_add(0x224);
    let def = h.definition(h.read_u32(body));
    let s = index.wrapping_mul(0x5c).wrapping_add(h.read_u32(def.wrapping_add(0x2c4)));
    let mut result = 0u8;
    if s16(h, s.wrapping_add(4)) > 0 && s16(h, r.wrapping_add(8)) < s16(h, s.wrapping_add(0xa)) {
        let clock = h.read_u32(CLOCK);
        let rate = i32::from(s16(h, clock.wrapping_add(2)));
        let rate = if rate == 0 { logging::gap!(1, "magazine tick fdd50: the tick rate word is zero (retail's idiv faults); divided by 1") } else { rate };
        let num = i32::from(s16(h, s.wrapping_add(4)));
        h.write_u16(r.wrapping_add(0xa), h.read_u16(r.wrapping_add(0xa)).wrapping_add((num % rate) as u16));
        h.write_u16(r.wrapping_add(8), (i32::from(s16(h, r.wrapping_add(8))) + num / rate) as u16);
        let fraction = s16(h, r.wrapping_add(0xa));
        if fraction >= rate as i16 {
            h.write_u16(r.wrapping_add(8), h.read_u16(r.wrapping_add(8)).wrapping_add(1));
            h.write_u16(r.wrapping_add(0xa), h.read_u16(r.wrapping_add(0xa)).wrapping_sub(rate as u16));
        }
        if s16(h, r.wrapping_add(8)) > s16(h, s.wrapping_add(0xa)) {
            h.write_u16(r.wrapping_add(8), h.read_u16(s.wrapping_add(0xa)));
        }
        h.call("magazine tick mark a7cd0", GuestCall::new(MARK).eax(object)).await;
        result = 1;
    }
    for at in [2u32, 0xc] {
        let v = s16(h, r.wrapping_add(at));
        if v > 0 {
            h.write_u16(r.wrapping_add(at), (v - 1) as u16);
            result = 1;
        }
    }
    let state = h.read_u16(r);
    if state != 0 {
        result = 1;
    }
    match state as i16 {
        1..=3 => {
            let count = s16(h, r.wrapping_add(2));
            if s16(h, r.wrapping_add(0xc)) > count {
                h.write_u16(r.wrapping_add(0xc), count as u16);
            }
            if h.read_u16(r.wrapping_add(0xc)) == 0 {
                h.call("magazine tick fill 102b90", GuestCall::new(FILL).edi(index).args([object])).await;
            }
            if h.read_u16(r.wrapping_add(2)) != 0 {
                return result;
            }
            let regs = h.call("magazine tick total 1008f0", GuestCall::new(TOTAL).eax(index).ecx(object).args([object, 0])).await;
            let total = regs.eax as i32;
            let selector = if h.read_u16(r) == 1 { 0 } else { 4 };
            let ecx = if selector == 0 { regs.ecx } else { object };
            h.call("magazine tick slot 105a80", GuestCall::new(INSTALL).eax(selector).ecx(ecx).args([object, index])).await;
            let bits = h.read_u8(body.wrapping_add(0x16e));
            let mut first = false;
            if (bits >> 1) & 1 != 0 {
                first = h.call("magazine tick start 102540", GuestCall::new(START).args([object, 0, 1])).await.eax as u8 != 0;
            }
            let mut second = false;
            if (bits >> 2) & 1 != 0 {
                second = h.call("magazine tick start 102540", GuestCall::new(START).args([object, 1, 1])).await.eax as u8 != 0;
            }
            if total > 0
                && s16(h, r.wrapping_add(8)) < s16(h, s.wrapping_add(0xa))
                && h.read_u8(s) & 1 == 0
                && !first
                && !second
                && notice(h, object, index).await as u8 != 0
            {
                return result;
            }
            finish(h, object, index, u8::from(first || second)).await;
        }
        5 => {
            h.call("magazine tick begin 102cc0", GuestCall::new(BEGIN).edi(object).args([index])).await;
        }
        6
            if h.read_u16(r.wrapping_add(2)) == 0 => {
                h.call("magazine tick slot 105a80", GuestCall::new(INSTALL).eax(0).ecx(object).args([object, index])).await;
            }
        _ => {}
    }
    result
}
