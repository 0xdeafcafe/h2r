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
use guest_layout::Off;
use sim_tags::generated::layout::{Weap, WeapMagazines};

use super::NONE;
use crate::callout::Callout;
use crate::fields::{Fields, kind_part};
use crate::unit_part::UnitPart;
use crate::weapon::part::{MagazineState, WeaponPart, magazine_state};

/// The entry's pushes and locals down to the lowest `esp`.
pub const FRAME: u32 = 0x1c;

/// The guest functions the tick calls.
pub mod callee {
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
}

/// The guest globals the tick reads.
pub mod global {
    /// `[510c54]`: the clock record; its word `+2` is the tick rate.
    pub const CLOCK: u32 = 0x0051_0c54;
}

use callee::*;
use global::*;

/// [`WeaponPart::FLAGS`] bit 0: the weapon is in a holder's hand.
const HELD: u32 = 1;
/// [`WeaponPart::SHOT_FLAGS`] bits: the first and second barrel start again
/// once the refill is done.
const RESTART_FIRST: u8 = 1 << 1;
const RESTART_SECOND: u8 = 1 << 2;
/// [`WeapMagazines::FLAGS`] bit 0: the magazine is told to nobody.
const SILENT: u32 = 1;

/// The magazine slot's states.
const REFILL_FIRST: i16 = 1;
const REFILL_LAST: i16 = 3;
const BEGIN_RELOAD: i16 = 5;
const INSTALL_SLOT: i16 = 6;

/// The weapon a unit holds in the hand whose index byte is `hand` of its
/// unit part (`movsx`; `-1` is none): its handle among the unit's weapons.
fn in_hand<G: Fields + ?Sized>(h: &G, unit: u32, hand: Off<i8>) -> u32 {
    let part = kind_part(unit);
    let index = h.field(part, hand);
    if index == -1 {
        return NONE;
    }
    h.element(part, UnitPart::WEAPONS, i32::from(index) as u32).0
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
    let part = kind_part(body);
    let holder = if h.field(part, WeaponPart::FLAGS) & HELD != 0 { h.field(part, WeaponPart::HOLDER) } else { NONE };
    let none = body & 0xffff_ff00;
    if holder == NONE {
        return none;
    }
    let unit = h.body(Datum(holder));
    let first = object == in_hand(h, unit, UnitPart::WEAPON_INDEX);
    let second = in_hand(h, unit, UnitPart::LEFT_WEAPON_INDEX);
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
    let slot = magazine_state(body, i32::from(magazine as u16 as i16) as u32);
    let code = if flag != 0 {
        Some(0)
    } else {
        match h.field(slot, MagazineState::STATE) {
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
    let r = magazine_state(body, index);
    let def = h.definition(h.read_u32(body));
    let s = index.wrapping_mul(WeapMagazines::SIZE).wrapping_add(h.field(def, Weap::MAGAZINES));
    let limit = |h: &H| h.field(s, WeapMagazines::ROUNDS_LOADED_MAXIMUM);
    let loaded = |h: &H| h.field(r, MagazineState::ROUNDS_LOADED) as i16;
    let mut result = 0u8;
    if h.field(s, WeapMagazines::ROUNDS_RECHARGED) > 0 && loaded(h) < limit(h) {
        let clock = h.read_u32(CLOCK);
        let rate = i32::from(h.read_u16(clock.wrapping_add(2)) as i16);
        let rate = if rate == 0 { logging::gap!(1, "magazine tick fdd50: the tick rate word is zero (retail's idiv faults); divided by 1") } else { rate };
        let num = i32::from(h.field(s, WeapMagazines::ROUNDS_RECHARGED));
        let fraction = h.field(r, MagazineState::FRACTION).wrapping_add((num % rate) as i16);
        h.set_field(r, MagazineState::FRACTION, fraction);
        h.set_field(r, MagazineState::ROUNDS_LOADED, (i32::from(loaded(h)) + num / rate) as u16);
        if h.field(r, MagazineState::FRACTION) >= rate as i16 {
            h.set_field(r, MagazineState::ROUNDS_LOADED, h.field(r, MagazineState::ROUNDS_LOADED).wrapping_add(1));
            h.set_field(r, MagazineState::FRACTION, h.field(r, MagazineState::FRACTION).wrapping_sub(rate as i16));
        }
        if loaded(h) > limit(h) {
            h.set_field(r, MagazineState::ROUNDS_LOADED, limit(h) as u16);
        }
        h.call("magazine tick mark a7cd0", GuestCall::new(MARK).eax(object)).await;
        result = 1;
    }
    for countdown in [MagazineState::COUNTDOWN, MagazineState::HOLD] {
        let v = h.field(r, countdown);
        if v > 0 {
            h.set_field(r, countdown, v - 1);
            result = 1;
        }
    }
    let state = h.field(r, MagazineState::STATE);
    if state != 0 {
        result = 1;
    }
    match state {
        REFILL_FIRST..=REFILL_LAST => {
            let count = h.field(r, MagazineState::COUNTDOWN);
            if h.field(r, MagazineState::HOLD) > count {
                h.set_field(r, MagazineState::HOLD, count);
            }
            if h.field(r, MagazineState::HOLD) == 0 {
                h.call("magazine tick fill 102b90", GuestCall::new(FILL).edi(index).args([object])).await;
            }
            if h.field(r, MagazineState::COUNTDOWN) != 0 {
                return result;
            }
            let regs = h.call("magazine tick total 1008f0", GuestCall::new(TOTAL).eax(index).ecx(object).args([object, 0])).await;
            let total = regs.eax as i32;
            let selector = if h.field(r, MagazineState::STATE) == 1 { 0 } else { 4 };
            let ecx = if selector == 0 { regs.ecx } else { object };
            h.call("magazine tick slot 105a80", GuestCall::new(INSTALL).eax(selector).ecx(ecx).args([object, index])).await;
            let bits = h.field(kind_part(body), WeaponPart::SHOT_FLAGS);
            let mut first = false;
            if bits & RESTART_FIRST != 0 {
                first = h.call("magazine tick start 102540", GuestCall::new(START).args([object, 0, 1])).await.eax as u8 != 0;
            }
            let mut second = false;
            if bits & RESTART_SECOND != 0 {
                second = h.call("magazine tick start 102540", GuestCall::new(START).args([object, 1, 1])).await.eax as u8 != 0;
            }
            if total > 0
                && loaded(h) < limit(h)
                && h.field(s, WeapMagazines::FLAGS) & SILENT == 0
                && !first
                && !second
                && notice(h, object, index).await as u8 != 0
            {
                return result;
            }
            finish(h, object, index, u8::from(first || second)).await;
        }
        BEGIN_RELOAD => {
            h.call("magazine tick begin 102cc0", GuestCall::new(BEGIN).edi(object).args([index])).await;
        }
        INSTALL_SLOT if h.field(r, MagazineState::COUNTDOWN) == 0 => {
            h.call("magazine tick slot 105a80", GuestCall::new(INSTALL).eax(0).ecx(object).args([object, index])).await;
        }
        _ => {}
    }
    result
}
