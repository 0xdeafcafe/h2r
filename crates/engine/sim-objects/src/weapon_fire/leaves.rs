//! The barrel fire's small callees as typed kernels
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Weapon fire"), each read at its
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

use guest_layout::entry::GuestCall;
use guest_layout::{Datum, Off};
use sim_tags::generated::layout::{Bipd, HlmtTargets, Hlmt, Obje, Weap, WeapTriggers};

use super::NONE;
use crate::callout::{Callout, bit};
use crate::damage::guest::{GuestMem, IMAGE_ONE, unit_kind};
use crate::fields::{Fields, kind_part};
use crate::object_core::ObjectCore;
use crate::unit_part::UnitPart;
use crate::weapon::part::{TriggerState, WeaponPart, trigger_state};

/// The guest globals the leaves read.
pub mod global {
    /// The clock record's pointer; its `f32` `+4` is the seconds per tick.
    pub const CLOCK: u32 = 0x0051_0c54;
    /// `[45df2c]`: the charge scale.
    pub const CHARGE_SCALE: u32 = 0x0045_df2c;
}

use global::*;

/// The unit definition's flag word (`+bc`), which no generated field names.
const UNIT_FLAGS: Off<u32> = Off::new(0xbc);
/// [`UNIT_FLAGS`] bit 26: the unit's own owner is its parent's.
const OWNER_FROM_PARENT: u32 = 26;
/// The float before an object's health that the alive test also needs
/// above zero.
const ALIVE_GATE: Off<f32> = Off::new(0xe8);
/// [`WeaponPart::FLAGS`] bit 0: the weapon is in a holder's hand.
const HELD: u32 = 1;
/// A trigger's state that [`entry_shape`] requires: charged.
const TRIGGER_CHARGED: u8 = 2;
/// The first trigger's behavior and secondary action that [`entry_shape`]
/// needs.
const BEHAVIOR_NEEDED: u16 = 2;
const SECONDARY_ACTION_NEEDED: u16 = 1;
/// The unit type of a biped.
const BIPED: u8 = 0;
/// [`Bipd::LOCK_ON_FLAGS`] bits the seat test reads: the unit is a seat
/// while it is alive, or unconditionally.
const LOCK_ALIVE: u32 = 2;
const LOCK_ALWAYS: u32 = 4;
/// [`HlmtTargets::FLAGS`] bits the seat test reads, the same two ways.
const TARGET_ALIVE: u32 = 2;
const TARGET_ALWAYS: u32 = 0x10;

/// `101f20 (eax: weapon) -> eax`: the holder handle while flags `+12c` bit 0
/// is set.
pub fn held_by<H: GuestMem + ?Sized>(h: &H, weapon: Datum) -> u32 {
    let part = kind_part(h.body(weapon));
    if h.field(part, WeaponPart::FLAGS) & HELD != 0 { h.field(part, WeaponPart::HOLDER) } else { NONE }
}

/// `101fb0 (eax: weapon) -> eax`. The parent is looked up with types 3
/// (`badc0`); a parent whose definition `+bc` bit 26 is set and whose own
/// parent is a biped or vehicle answers that grandparent's `+24c` (the
/// grandparent itself when that is none); otherwise the parent's `+24c`
/// (the parent handle when none).
pub async fn owner<H: Callout>(h: &mut H, weapon: Datum) -> u32 {
    let parent = h.field(h.body(weapon), ObjectCore::PARENT).0;
    if parent == NONE {
        return NONE;
    }
    let o = h.call("weapon owner lookup badc0", GuestCall::new(super::callee::GET_TYPED).eax(parent).args([3])).await.eax;
    if o == 0 {
        return NONE;
    }
    let def = h.definition(h.field(o, ObjectCore::DEFINITION).0);
    if bit(h.field(def, UNIT_FLAGS), OWNER_FROM_PARENT) {
        let p = h.field(o, ObjectCore::PARENT).0;
        if p != NONE && unit_kind(h.read_u8(h.header(Datum(p)).wrapping_add(3))) {
            let c = h.field(kind_part(h.body(Datum(p))), UnitPart::GUNNER).0;
            return if c == NONE { p } else { c };
        }
    }
    let c = h.field(kind_part(o), UnitPart::GUNNER).0;
    if c == NONE { parent } else { c }
}

/// `101690 (stack: weapon) -> al`; `ret 4`: the weapon's parent is a biped
/// or vehicle that can act (`cd660`) and has the weapon in slot `+212` or
/// `+213` (`cbd50`, which gets the sign-extended slot byte in `cx` over the
/// body address's high half in `ecx`).
pub async fn in_hands<H: Callout>(h: &mut H, weapon: Datum) -> bool {
    let b = h.body(weapon);
    let parent = h.field(b, ObjectCore::PARENT).0;
    if parent == NONE {
        return false;
    }
    if !unit_kind(h.field(h.body(Datum(parent)), ObjectCore::BODY_KIND)) {
        return false;
    }
    if h.call("weapon in hands cd660", GuestCall::new(super::callee::UNIT_CAN_ACT).eax(parent)).await.eax & 0xff == 0 {
        return false;
    }
    // Retail reads the parent again.
    let parent = h.field(b, ObjectCore::PARENT).0;
    let unit = h.body(Datum(parent));
    for hand in [UnitPart::WEAPON_INDEX, UnitPart::LEFT_WEAPON_INDEX] {
        let slot = i16::from(h.field(kind_part(unit), hand)) as u16;
        let ecx = (unit & 0xffff_0000) | u32::from(slot);
        let got = h.call("weapon in hands cbd50", GuestCall::new(super::callee::UNIT_SLOT_WEAPON).eax(parent).ecx(ecx)).await.eax;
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
    let tag = h.field(b, ObjectCore::DEFINITION).0;
    let def = h.definition(tag);
    let high = ((tag & 0xffff) << 4) & !0xff;
    if h.field(def, Weap::TRIGGERS_COUNT) <= 0 {
        return high;
    }
    let block = h.field(def, Weap::TRIGGERS);
    if strict == 0 && h.field(trigger_state(b, 0), TriggerState::STATE) != TRIGGER_CHARGED {
        return high;
    }
    let ok = h.field(block, WeapTriggers::BEHAVIOR) == BEHAVIOR_NEEDED && h.field(block, WeapTriggers::SECONDARY_ACTION) == SECONDARY_ACTION_NEEDED;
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
    let unit = h.call("weapon seat lookup badc0", GuestCall::new(super::callee::GET_TYPED).eax(handle).args([NONE])).await.eax;
    if unit == 0 {
        return false;
    }
    let alive = h.field(unit, ObjectCore::SHIELD) > 0.0 && h.field(unit, ALIVE_GATE) > 0.0;
    let def = h.definition(h.field(unit, ObjectCore::DEFINITION).0);
    let mut found = false;
    if h.field(unit, ObjectCore::BODY_KIND) & 31 == BIPED {
        let flags = h.field(def, Bipd::LOCK_ON_FLAGS);
        found = (flags & LOCK_ALIVE != 0 && alive) || flags & LOCK_ALWAYS != 0;
    }
    let model = h.field(def, Obje::MODEL).0;
    let index = h.read_u32(record.wrapping_add(4));
    if model != NONE && index != NONE {
        let model = h.definition(model);
        if (index as i32) < h.field(model, Hlmt::TARGETS_COUNT) {
            let block = h.field(model, Hlmt::TARGETS);
            let flags = h.field(block.wrapping_add(index.wrapping_mul(HlmtTargets::SIZE)), HlmtTargets::FLAGS);
            if (flags & TARGET_ALIVE != 0 && alive) || flags & TARGET_ALWAYS != 0 {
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
    let one = h.f32_at(IMAGE_ONE);
    if unit == NONE || weapon == NONE {
        return one;
    }
    let part = kind_part(h.body(Datum(unit)));
    let slot = i16::from(h.field(part, UnitPart::WEAPON_INDEX));
    let primary = if slot == -1 { NONE } else { h.element(part, UnitPart::WEAPONS, i32::from(slot) as u32).0 };
    let byte = h.field(part, if primary == weapon { UnitPart::TIMER_C } else { UnitPart::TIMER_B });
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
