//! The barrel start test `102540` as a typed kernel
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Weapon update callees"), read at
//! its address with `h2 disasm`.
//!
//! `102540 (stack: object, barrel, deferred byte) -> al`; `ret 0c`. Whether
//! barrel `barrel` may start: the barrel's block (`+1a4`, `0x34` bytes) and
//! definition record (`+2d4`, `0xec` bytes) are checked against the
//! definition's flags (`+12c`: bit 11 the game-mode gate `106030` while the
//! heat `+184` has reached one and the block's flag bit 6 is set; bit 25 the
//! parent's `+10a` bit 2; bit 19 a holder of type 1 with a positive import
//! fraction `d1210`), the block's flags and state, the body's `+16c` bit 1,
//! the two-barrel pairing of a one-trigger weapon and the magazine's rounds.
//! A started magazine with rounds tells the feedback `105fa0(0)` and
//! installs slot selector 5 (`105a80`) when it is not deferred; the answer
//! is false when the location test `11c120` of the object's position
//! (`b9dd0`, into the frame's vector at `esp - 0xc`) is true. `eax` leaves
//! as `al`.

use guest_layout::Datum;
use guest_layout::entry::GuestCall;
use sim_tags::generated::layout::{Weap, WeapBarrels, WeapTriggers};

use super::NONE;
use crate::callout::Callout;
use crate::damage::guest::{IMAGE_ONE, IMAGE_ZERO};
use crate::fields::{Fields, kind_part};
use crate::object_core::ObjectCore;
use crate::weapon::part::{BarrelState, MagazineState, WeaponPart, barrel_state, magazine_state};

/// The entry's pushes and locals down to the lowest `esp`.
pub const FRAME: u32 = 0x28;

guest_layout::layout! {
    /// The start test's frame (`esp` once its registers are pushed).
    pub struct Frame: 0x28 {
        /// The object's world position (`b9dd0`).
        POSITION position @ 0x1c: [f32; 3],
    }
}

/// The guest functions the start test calls.
pub mod callee {
    /// `(eax: object) -> al`, the game-mode gate.
    pub const MODE_GATE: u32 = 0x0010_6030;
    /// `(eax: unit) -> xmm0`, the unit's import fraction (typed, `UNIT_IMPORT_FRACTION`).
    pub const IMPORT_FRACTION: u32 = 0x000d_1210;
    /// `(ebx: object; stack: code); ret 4`, the feedback (typed, `WEAPON_FEEDBACK`).
    pub const FEEDBACK: u32 = 0x0010_5fa0;
    /// `(eax: selector; stack: object, slot); ret 8`, the slot installer (typed, `WEAPON_SLOT_INSTALL`).
    pub const SLOT: u32 = 0x0010_5a80;
    /// `(ecx: location, edi: point; stack: out) -> al`; `ret 4`, the location's plane test (`LOCATION_PLANE_TEST`).
    pub const LOCATION_TEST: u32 = 0x0011_c120;
}

use callee::*;

/// [`Weap::WEAPON_FLAGS`] bits the start test reads.
mod weapon_flag {
    /// A hot weapon with a held-back barrel waits on the mode gate.
    pub const GATED: u32 = 1 << 11;
    /// A weapon whose holder has an import fraction does not start.
    pub const IMPORT_STOPS: u32 = 1 << 19;
    /// A weapon whose parent has damage flag bit 2 does not start.
    pub const PARENT_STOPS: u32 = 1 << 25;
}

/// [`ObjectCore::DAMAGE_FLAGS`] bit 2, which stops a child weapon.
const PARENT_DAMAGED: u16 = 1 << 2;
/// [`BarrelState::FLAGS`] bit 6, the barrel is held back; bit 2 stops the
/// start.
const HELD_BACK: u8 = 1 << 6;
const BARREL_STOPPED: u8 = 1 << 2;
/// The barrel state in which it cannot start.
const BARREL_BUSY: u8 = 2;
/// [`WeaponPart::FIRED_FLAGS`] bit 1: a start has been requested.
const START_QUEUED: u8 = 1 << 1;
/// The weapon type of a weapon whose reload is installed by the start.
const RELOADS: u16 = 1;
/// [`WeapTriggers::BEHAVIOR`] of a one-trigger, two-barrel weapon that
/// waits for the other barrel.
const BEHAVIOR_PAIRED: u16 = 5;
/// [`WeapBarrels::FLAGS`] bit 2: the barrel fires with fewer rounds
/// loaded than a shot takes.
const FIRES_SHORT: u32 = 1 << 2;
/// The unit type bit of a vehicle, the holder kind with an import fraction.
const VEHICLE_KIND: u32 = 2;

/// `102540`.
pub async fn start<H: Callout>(h: &mut H, entry_esp: u32, object: u32, barrel: u32, deferred: u32) -> bool {
    let s = entry_esp.wrapping_sub(FRAME);
    h.enter(s);
    let barrel16 = barrel as u16;
    let index = i32::from(barrel16 as i16);
    let body = h.body(Datum(object));
    let part = kind_part(body);
    let def = h.definition(h.field(body, ObjectCore::DEFINITION).0);
    if index < 0 || index >= h.field(def, Weap::BARRELS_COUNT) {
        return false;
    }
    let block = barrel_state(body, index as u32);
    let rec = h.field(def, Weap::BARRELS).wrapping_add((index as u32).wrapping_mul(WeapBarrels::SIZE));
    let holder = if h.field(part, WeaponPart::FLAGS) & 1 != 0 { h.field(part, WeaponPart::HOLDER) } else { NONE };
    let def_flags = h.field(def, Weap::WEAPON_FLAGS);
    // `comiss; jb`: below one, or unordered, skips the gate.
    if def_flags & weapon_flag::GATED != 0
        && !(h.field(part, WeaponPart::AGE) < h.f32_at(IMAGE_ONE))
        && h.field(block, BarrelState::FLAGS) & HELD_BACK != 0
        && h.call("barrel start gate 106030", GuestCall::new(MODE_GATE).eax(object)).await.eax as u8 == 0
    {
        return false;
    }
    if def_flags & weapon_flag::PARENT_STOPS != 0 {
        let parent = h.field(body, ObjectCore::PARENT).0;
        if parent != NONE && h.field(h.body(Datum(parent)), ObjectCore::DAMAGE_FLAGS) & PARENT_DAMAGED != 0 {
            return false;
        }
    }
    let flags = h.field(block, BarrelState::FLAGS);
    if flags & BARREL_STOPPED != 0 || h.field(block, BarrelState::STATE) == BARREL_BUSY {
        return false;
    }
    if def_flags & weapon_flag::IMPORT_STOPS != 0 && holder != NONE {
        let kind = h.read_u8(h.header(Datum(holder)).wrapping_add(3));
        if (1u32 << (kind & 31)) & VEHICLE_KIND != 0 {
            let r = h.call("barrel start import fraction d1210", GuestCall::new(IMPORT_FRACTION).eax(holder)).await;
            if f32::from_bits(r.xmm0 as u32) > h.f32_at(IMAGE_ZERO) {
                return false;
            }
        }
    }
    if h.field(part, WeaponPart::FIRED_FLAGS) & START_QUEUED != 0 {
        return false;
    }
    if h.field(def, Weap::TRIGGERS_COUNT) == 1 && h.field(def, Weap::BARRELS_COUNT) == 2 {
        let trigger = h.field(def, Weap::TRIGGERS);
        if h.field(trigger, WeapTriggers::BEHAVIOR) == BEHAVIOR_PAIRED {
            let other = u32::from(barrel16 == 0);
            if h.field(barrel_state(body, other), BarrelState::STATE) == BARREL_BUSY {
                return false;
            }
        }
    }
    let magazine = h.field(rec, WeapBarrels::MAGAZINE_INDEX) as u16;
    if magazine != 0xffff {
        // `mov bp, word`: the holder handle's high half stays in `ebp`.
        let word = (holder & 0xffff_0000) | u32::from(magazine);
        let record = magazine_state(body, i32::from(magazine as i16) as u32);
        let rounds = h.field(record, MagazineState::ROUNDS_LOADED) as i16;
        if rounds < h.field(rec, WeapBarrels::ROUNDS_PER_SHOT) as i16 && h.field(rec, WeapBarrels::FLAGS) & FIRES_SHORT == 0 {
            if h.field(def, Weap::WEAPON_TYPE) == RELOADS || flags & HELD_BACK != 0 {
                return false;
            }
        }
        if rounds < h.field(rec, WeapBarrels::MINIMUM_ROUNDS_LOADED) as i16 && flags & HELD_BACK != 0 {
            return false;
        }
        if h.field(record, MagazineState::STATE) != 0 && deferred as u8 == 0 {
            if h.field(def, Weap::WEAPON_TYPE) != RELOADS {
                return false;
            }
            let feedback = h.call("barrel start feedback 105fa0", GuestCall::new(FEEDBACK).ecx(record).ebx(object).args([0])).await;
            h.call("barrel start slot 105a80", GuestCall::new(SLOT).eax(5).ecx(feedback.ecx).args([object, word])).await;
        }
    }
    let position = h.call("barrel start position b9dd0", GuestCall::new(super::callee::WORLD_POSITION).eax(object).esi(Frame::POSITION.at(s))).await.eax;
    let blocked = h
        .call("barrel start location test 11c120", GuestCall::new(LOCATION_TEST).ecx(ObjectCore::LOCATION.at(body)).edi(position).args([0]))
        .await
        .eax as u8
        != 0;
    !blocked
}
