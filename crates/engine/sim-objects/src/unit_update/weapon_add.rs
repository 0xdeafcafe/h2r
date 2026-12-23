//! `cd0c0 (unit, weapon, mode: stack) -> al`, `ret 0xc`: the unit takes the
//! weapon in the way `mode` names (0 to 7: stow, ready, drop the held one,
//! the two hands' swaps, and the second-hand modes 5 to 7), as a kernel
//! over a [`Callout`] host, transcribed from `h2 disasm`
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Unit animation
//! requests"). `U` is the unit's body, `W` the weapon's.
//!
//! `101640` runs as its kernel ([`crate::weapon::leaves::either_flag`]);
//! every other callee is a guest call at retail's `ESP` (`E-60`) and
//! registers. Retail keeps two flag bytes in the unit's argument slot
//! `E+4` and lends it to `cd7b0` as its out pair, then stores `cd620`'s
//! slot there; the kernel writes the slot as retail does. The two
//! requests `e6900` reads lie at `E-40` and `E-20`, as retail builds them.

use guest_layout::Datum;
use guest_layout::entry::GuestCall;
use sim_tags::generated::layout::Weap;

use crate::callout::Callout;
use crate::fields::{Fields, kind_part};
use crate::object_core::ObjectCore;
use crate::unit_part::UnitPart;
use crate::weapon::part::WeaponPart;
use crate::weapon::leaves::either_flag;

const NONE: u32 = u32::MAX;

/// `cd0c0`'s frame (`sub esp, 50h` and four pushes).
pub const FRAME: u32 = 0x60;

/// The guest functions.
pub mod callee {
    /// `cd6a0 (edx weapon; unit, -1) -> al`, `ret 8`: the unit may take it.
    pub const MAY_TAKE: u32 = 0x000c_d6a0;
    /// `ccff0 (unit)`, `ret 4`: the held weapon dropped.
    pub const DROP_HELD: u32 = 0x000c_cff0;
    /// `cbd50 (eax unit, cx slot) -> eax`: the weapon in a slot, or none.
    pub const SLOT_WEAPON: u32 = 0x000c_bd50;
    /// `e6900 (eax unit, edi request) -> al`: the unit's action request.
    pub const REQUEST: u32 = 0x000e_6900;
    /// `cd7b0 (unit, weapon, out pair) -> al`, `ret 0xc`.
    pub const FITS: u32 = 0x000c_d7b0;
    /// `cd4e0 (ebx unit; a, b) -> al`, `ret 8`.
    pub const SWAP: u32 = 0x000c_d4e0;
    /// `e68c0 (ecx kind; unit) -> al`, `ret 4`: the unit's action.
    pub const ACTION: u32 = 0x000e_68c0;
    /// `cbe60 (eax unit) -> eax`.
    pub const SECOND_WEAPON: u32 = 0x000c_be60;
    /// `cd620 (eax unit) -> eax`: a free slot, `ffff` low for none.
    pub const FREE_SLOT: u32 = 0x000c_d620;
    /// `b9a90 (ebx object, edx body)`: the weapon detached from its parent.
    pub const DETACH: u32 = 0x000b_9a90;
    /// `cea70 (ecx weapon, eax -1, dx slot; unit)`, `ret 4`.
    pub const ATTACH: u32 = 0x000c_ea70;
    /// `cdeb0 (unit, -1, slot word, 0) -> al`, `ret 0x10`.
    pub const READY_SLOT: u32 = 0x000c_deb0;
    /// `1520f0 (eax actor)`.
    pub const ACTOR_NOTICE: u32 = 0x0015_20f0;
    /// `a8a30 (ecx unit, edx tag)`.
    pub const PICKUP_NOTICE: u32 = 0x000a_8a30;
}

/// The guest globals and image constants.
pub mod global {
    /// The objects' pointer, whose `+44` is the data.
    pub const OBJECTS: u32 = 0x004e_0300;
}

/// `101640` as its kernel: bit 22 or 23 of the weapon definition's `+12c`.
fn either<H: Callout>(h: &H, weapon: u32) -> bool {
    let def = h.definition(h.read_u32(h.body(Datum(weapon))));
    either_flag(h.field(def, Weap::WEAPON_FLAGS)) as u8 != 0
}

/// The eight-word request `e6900` reads, built at `at`.
fn put_request<H: Callout>(h: &mut H, at: u32, kind: u32, second: bool) {
    for i in 0..8 {
        h.write_u32(at.wrapping_add(4 * i), 0);
    }
    h.write_u32(at, kind);
    h.write_u8(at.wrapping_add(4), 1);
    if second {
        h.write_u8(at.wrapping_add(5), 1);
    }
}

/// `cd0c0`. `e` is the entry `ESP`.
///
/// Refused (0) when the weapon is flagged (bit 7 of `W+4`, bit 0 of
/// `W+12c`) or `cd6a0` refuses. The mode's preparation: 2 drops the held
/// weapon; 5 to 7 need the weapon in slot `U+212` to exist and both
/// weapons to pass `101640` (6 then requests action `13`); 3 and 4 swap
/// against the weapon in slot `U+213` (`cd7b0`, `cd4e0` or action `13`),
/// and 4 then requests action 9, swaps (`cd4e0`) or acts (`e68c0` 9),
/// whose `al` must be set. Then `cd7b0` must fit the weapon (its second
/// byte for modes 5 to 7, its first otherwise), `cd620` give a slot, a
/// parented weapon is detached (`b9a90`) and attached (`cea70`); the mode
/// then readies the slot (0, 1: `cdeb0` into `U+216`, 1 requesting action
/// 8 when it is the new slot), stores it (2 to 4 in `U+216` with action 8;
/// 5 and 6 in `U+217` with action `12`; 7 in `U+217` requesting action
/// `12`), the actor is told (`1520f0`), and modes other than 1 and 7 tell
/// the pickup (`a8a30`). The answer is then 1.
pub async fn add_weapon<H: Callout>(h: &mut H, e: u32, unit: u32, weapon: u32, mode: u16) -> u8 {
    let s = e.wrapping_sub(FRAME);
    let slot_arg = e.wrapping_add(4);
    let wbody = h.body(Datum(weapon));
    let ubody = h.body(Datum(unit));
    // The unit's argument slot keeps a flag in its low byte.
    let flag_byte = |h: &mut H, v: u8| h.write_u8(slot_arg, v);
    let flagged = (h.field(wbody, ObjectCore::BODY_FLAGS) >> 7) as u8 & 1;
    flag_byte(h, flagged);
    if flagged != 0 {
        return 0;
    }
    let flagged = (h.field(kind_part(wbody), WeaponPart::FLAGS) as u8) & 1;
    flag_byte(h, flagged);
    if flagged != 0 {
        return 0;
    }
    let g = GuestCall::new(callee::MAY_TAKE).edx(weapon).args([unit, NONE]);
    if h.call("unit add weapon cd6a0", g).await.eax as u8 == 0 {
        return 0;
    }
    flag_byte(h, 1);
    let mut flag = 1u8;
    let request_at = s.wrapping_add(0x40);
    match mode {
        2 => {
            h.call("unit add weapon ccff0", GuestCall::new(callee::DROP_HELD).args([unit])).await;
        }
        5..=7 => {
            let data = h.read_u32(h.read_u32(global::OBJECTS).wrapping_add(0x44));
            let ub = h.body(Datum(unit));
            let cx = (data & 0xffff_0000) | u32::from(i16::from(h.field(kind_part(ub), UnitPart::WEAPON_INDEX)) as u16);
            let g = GuestCall::new(callee::SLOT_WEAPON).eax(unit).ecx(cx);
            let held = h.call("unit add weapon cbd50", g).await.eax;
            if held == NONE || !either(h, held) || !either(h, weapon) {
                return 0;
            }
            flag_byte(h, 1);
            if mode == 6 {
                put_request(h, request_at, 0x13, false);
                let g = GuestCall::new(callee::REQUEST).eax(unit).edi(request_at);
                flag = h.call("unit add weapon e6900", g).await.eax as u8;
                flag_byte(h, flag);
                if flag == 0 {
                    return 0;
                }
            }
        }
        3 | 4 => {
            let objects = h.read_u32(global::OBJECTS);
            let ub = h.body(Datum(unit));
            let cx = (objects & 0xffff_0000) | u32::from(i16::from(h.field(kind_part(ub), UnitPart::LEFT_WEAPON_INDEX)) as u16);
            let g = GuestCall::new(callee::SLOT_WEAPON).eax(unit).ecx(cx);
            let other = h.call("unit add weapon cbd50", g).await.eax;
            if other != NONE && !(either(h, weapon) && either(h, other)) {
                let pair = s.wrapping_add(0x1c);
                let g = GuestCall::new(callee::FITS).args([unit, other, pair]);
                let fits = h.call("unit add weapon cd7b0", g).await.eax as u8 != 0;
                let swapped = fits
                    && h.read_u8(pair.wrapping_add(1)) != 0
                    && h.call("unit add weapon cd4e0", GuestCall::new(callee::SWAP).ebx(unit).args([1, 1])).await.eax as u8
                        != 0;
                if !swapped {
                    h.call("unit add weapon e68c0", GuestCall::new(callee::ACTION).ecx(0x13).args([unit])).await;
                }
            }
            if mode == 4 {
                let second = h.call("unit add weapon cbe60", GuestCall::new(callee::SECOND_WEAPON).eax(unit)).await.eax;
                flag = if second != NONE {
                    put_request(h, request_at, 9, false);
                    let g = GuestCall::new(callee::REQUEST).eax(unit).edi(request_at);
                    h.call("unit add weapon e6900", g).await.eax as u8
                } else if other != NONE {
                    h.call("unit add weapon cd4e0", GuestCall::new(callee::SWAP).ebx(unit).args([0, 1])).await.eax as u8
                } else {
                    h.call("unit add weapon e68c0", GuestCall::new(callee::ACTION).ecx(9).args([unit])).await.eax as u8
                };
                flag_byte(h, flag);
                if flag == 0 {
                    return 0;
                }
            }
        }
        _ => {}
    }
    if flag == 0 {
        return 0;
    }
    let second = u32::from((5..=7).contains(&mode));
    let g = GuestCall::new(callee::FITS).args([unit, weapon, slot_arg]);
    if h.call("unit add weapon cd7b0", g).await.eax as u8 == 0 {
        return 0;
    }
    if h.read_u8(slot_arg.wrapping_add(second)) == 0 {
        return 0;
    }
    let slot = h.call("unit add weapon cd620", GuestCall::new(callee::FREE_SLOT).eax(unit)).await.eax;
    h.write_u32(slot_arg, slot);
    if slot as u16 == 0xffff {
        return 0;
    }
    if h.field(wbody, ObjectCore::PARENT).0 != NONE {
        let g = GuestCall::new(callee::DETACH).ebx(weapon).edx(wbody);
        h.call("unit add weapon b9a90", g).await;
    }
    let g = GuestCall::new(callee::ATTACH).eax(NONE).ecx(weapon).edx(slot).args([unit]);
    let after = h.call("unit add weapon cea70", g).await;
    let index = slot as u8;
    match mode {
        0 | 1 => {
            let byte = i16::from(h.field(kind_part(ubody), UnitPart::WEAPON_INDEX)) as u16;
            let word = (after.ecx & 0xffff_0000) | u32::from(byte);
            let g = GuestCall::new(callee::READY_SLOT).args([unit, NONE, word, 0]);
            let ready = h.call("unit add weapon cdeb0", g).await.eax as u8;
            h.set_element(kind_part(ubody), UnitPart::HELD_LAST, 0, ready as i8);
            if mode == 1 && i16::from(ready as i8) as u16 == slot as u16 {
                let at = s.wrapping_add(0x20);
                put_request(h, at, 8, true);
                h.call("unit add weapon e6900", GuestCall::new(callee::REQUEST).eax(unit).edi(at)).await;
            }
        }
        2..=4 => {
            h.set_element(kind_part(ubody), UnitPart::HELD_LAST, 0, index as i8);
            h.call("unit add weapon e68c0", GuestCall::new(callee::ACTION).ecx(8).args([unit])).await;
        }
        5 | 6 => {
            h.set_element(kind_part(ubody), UnitPart::HELD_LAST, 1, index as i8);
            h.call("unit add weapon e68c0", GuestCall::new(callee::ACTION).ecx(0x12).args([unit])).await;
        }
        7 => {
            put_request(h, request_at, 0x12, true);
            h.set_element(kind_part(ubody), UnitPart::HELD_LAST, 1, index as i8);
            h.call("unit add weapon e6900", GuestCall::new(callee::REQUEST).eax(unit).edi(request_at)).await;
        }
        _ => {
            logging::gap!((), "unit add weapon cd0c0: mode {mode} is past its jump table (0 to 7); no slot stored");
        }
    }
    let actor = h.field(kind_part(ubody), UnitPart::PLAYER).0;
    if actor != NONE {
        h.call("unit add weapon 1520f0", GuestCall::new(callee::ACTOR_NOTICE).eax(actor)).await;
    }
    if mode != 1 && mode != 7 {
        let g = GuestCall::new(callee::PICKUP_NOTICE).eax(wbody).ecx(unit).edx(h.read_u32(wbody));
        h.call("unit add weapon a8a30", g).await;
    }
    1
}
