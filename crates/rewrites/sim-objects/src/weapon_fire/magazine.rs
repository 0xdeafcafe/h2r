//! The magazine slot tick `fdd50` as a typed kernel
//! (docs/rewrites/sim-bridge/lifted-to-rust-map.md, "Weapon update callees"), read at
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

use guest_layout::Datum;
use guest_layout::entry::GuestCall;

use crate::callout::Callout;
use crate::damage::guest::GuestMem;

/// The entry's pushes and locals down to the lowest `esp`.
pub const FRAME: u32 = 0x1c;
/// `[510c54]`: the clock record; its word `+2` is the tick rate.
pub const CLOCK: u32 = 0x0051_0c54;
/// `(eax: object)`, marks the object's data changed.
pub const MARK: u32 = 0x000a_7cd0;
/// `(eax: object, esi: magazine; stack: flag byte); ret 4`, the slot's refill result.
pub const FINISH: u32 = 0x0010_2c60;
/// `(stack: object); ret 4` with `edi` the magazine, the slot's fill (typed, `WEAPON_MAGAZINE_FILL`).
pub const FILL: u32 = 0x0010_2b90;
/// `(stack: magazine); ret 4` with `edi` the object, the slot's begin (typed, `WEAPON_MAGAZINE_BEGIN`).
pub const BEGIN: u32 = 0x0010_2cc0;
/// `(eax: selector; stack: object, slot); ret 8`, the slot installer (typed, `WEAPON_SLOT_INSTALL`).
pub const INSTALL: u32 = 0x0010_5a80;
/// `(eax: magazine; stack: object, skip); ret 8`, the rounds total (typed, `WEAPON_AMMO_TOTAL`).
pub const TOTAL: u32 = 0x0010_08f0;
/// `(stack: object, magazine); ret 8`, the magazine's change notice.
pub const NOTICE: u32 = 0x000f_dc70;
/// `(stack: object, barrel, deferred) -> al; ret 0c`, the barrel start (typed, `WEAPON_START`).
pub const START: u32 = 0x0010_2540;

fn s16(h: &(impl GuestMem + ?Sized), at: u32) -> i16 {
    h.read_u16(at) as i16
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
        assert!(rate != 0, "magazine tick fdd50: the tick rate word is zero (retail's idiv faults)");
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
            let total = h.call("magazine tick total 1008f0", GuestCall::new(TOTAL).eax(index).args([object, 0])).await.eax as i32;
            let selector = if h.read_u16(r) == 1 { 0 } else { 4 };
            h.call("magazine tick slot 105a80", GuestCall::new(INSTALL).eax(selector).args([object, index])).await;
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
                && h.call("magazine tick notice fdc70", GuestCall::new(NOTICE).args([object, index])).await.eax as u8 != 0
            {
                return result;
            }
            let flag = (object & 0xffff_ff00) | u32::from(first || second);
            h.call("magazine tick finish 102c60", GuestCall::new(FINISH).eax(object).esi(index).args([flag])).await;
        }
        5 => {
            h.call("magazine tick begin 102cc0", GuestCall::new(BEGIN).edi(object).args([index])).await;
        }
        6 => {
            if h.read_u16(r.wrapping_add(2)) == 0 {
                h.call("magazine tick slot 105a80", GuestCall::new(INSTALL).eax(0).args([object, index])).await;
            }
        }
        _ => {}
    }
    result
}
