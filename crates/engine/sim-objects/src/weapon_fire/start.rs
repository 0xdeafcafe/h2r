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

use super::{NONE, addr};
use crate::callout::Callout;
use crate::damage::guest::{ONE, ZERO};

/// The entry's pushes and locals down to the lowest `esp`.
pub const FRAME: u32 = 0x28;
/// `(eax: object) -> al`, the game-mode gate.
pub const START_MODE_GATE: u32 = 0x0010_6030;
/// `(eax: unit) -> xmm0`, the unit's import fraction (typed, `UNIT_IMPORT_FRACTION`).
pub const START_IMPORT_FRACTION: u32 = 0x000d_1210;
/// `(ebx: object; stack: code); ret 4`, the feedback (typed, `WEAPON_FEEDBACK`).
pub const START_FEEDBACK: u32 = 0x0010_5fa0;
/// `(eax: selector; stack: object, slot); ret 8`, the slot installer (typed, `WEAPON_SLOT_INSTALL`).
pub const START_SLOT: u32 = 0x0010_5a80;
/// `(ecx: location, edi: point; stack: out) -> al`; `ret 4`, the location's plane test (`LOCATION_PLANE_TEST`).
pub const START_LOCATION_TEST: u32 = 0x0011_c120;

/// `102540`.
pub async fn start<H: Callout>(h: &mut H, entry_esp: u32, object: u32, barrel: u32, deferred: u32) -> bool {
    h.enter(entry_esp.wrapping_sub(FRAME));
    let barrel16 = barrel as u16;
    let index = i32::from(barrel16 as i16);
    let body = h.body(Datum(object));
    let def = h.definition(h.read_u32(body));
    if index < 0 || index >= (h.read_u32(def.wrapping_add(0x2d0)) as i32) {
        return false;
    }
    let block = body.wrapping_add((index as u32).wrapping_mul(0x34)).wrapping_add(0x1a4);
    let rec = h.read_u32(def.wrapping_add(0x2d4)).wrapping_add((index as u32).wrapping_mul(0xec));
    let holder = if h.read_u8(body.wrapping_add(0x12c)) & 1 != 0 { h.read_u32(body.wrapping_add(0x154)) } else { NONE };
    let def_flags = h.read_u32(def.wrapping_add(0x12c));
    // `comiss; jb`: below one, or unordered, skips the gate.
    if (def_flags >> 11) & 1 != 0
        && !(h.f32_at(body.wrapping_add(0x184)) < h.f32_at(ONE))
        && h.read_u8(block.wrapping_add(4)) & 0x40 != 0
        && h.call("barrel start gate 106030", GuestCall::new(START_MODE_GATE).eax(object)).await.eax as u8 == 0
    {
        return false;
    }
    if (def_flags >> 25) & 1 != 0 {
        let parent = h.read_u32(body.wrapping_add(0x14));
        if parent != NONE && (h.read_u8(h.body(Datum(parent)).wrapping_add(0x10a)) >> 2) & 1 != 0 {
            return false;
        }
    }
    let flags = u32::from(h.read_u16(block.wrapping_add(4)));
    if flags & 4 != 0 || h.read_u8(block.wrapping_add(1)) == 2 {
        return false;
    }
    if (def_flags >> 19) & 1 != 0 && holder != NONE {
        let kind = h.read_u8(h.header(Datum(holder)).wrapping_add(3));
        if (1u32 << (kind & 31)) & 2 != 0 {
            let r = h.call("barrel start import fraction d1210", GuestCall::new(START_IMPORT_FRACTION).eax(holder)).await;
            if f32::from_bits(r.xmm0 as u32) > h.f32_at(ZERO) {
                return false;
            }
        }
    }
    if (h.read_u8(body.wrapping_add(0x16c)) >> 1) & 1 != 0 {
        return false;
    }
    if h.read_u32(def.wrapping_add(0x2c8)) == 1 && h.read_u32(def.wrapping_add(0x2d0)) == 2 {
        let trigger = h.read_u32(def.wrapping_add(0x2cc));
        if h.read_u16(trigger.wrapping_add(6)) == 5 {
            let other = u32::from(barrel16 == 0);
            if h.read_u8(body.wrapping_add(other.wrapping_mul(0x34)).wrapping_add(0x1a5)) == 2 {
                return false;
            }
        }
    }
    let magazine = h.read_u16(rec.wrapping_add(0x28));
    if magazine != 0xffff {
        // `mov bp, word`: the holder handle's high half stays in `ebp`.
        let word = (holder & 0xffff_0000) | u32::from(magazine);
        let at = body.wrapping_add(((i32::from(magazine as i16)) as u32) << 4);
        let rounds = h.read_u16(at.wrapping_add(0x22c)) as i16;
        let record = at.wrapping_add(0x224);
        if rounds < (h.read_u16(rec.wrapping_add(0x2a)) as i16) && (h.read_u32(rec) >> 2) & 1 == 0 {
            if h.read_u16(def.wrapping_add(0x292)) == 1 || flags & 0x40 != 0 {
                return false;
            }
        }
        if rounds < (h.read_u16(rec.wrapping_add(0x2c)) as i16) && flags & 0x40 != 0 {
            return false;
        }
        if h.read_u16(record) != 0 && deferred as u8 == 0 {
            if h.read_u16(def.wrapping_add(0x292)) != 1 {
                return false;
            }
            let feedback = h.call("barrel start feedback 105fa0", GuestCall::new(START_FEEDBACK).ecx(record).ebx(object).args([0])).await;
            h.call("barrel start slot 105a80", GuestCall::new(START_SLOT).eax(5).ecx(feedback.ecx).args([object, word])).await;
        }
    }
    let vector = entry_esp.wrapping_sub(0xc);
    let position = h.call("barrel start position b9dd0", GuestCall::new(addr::WORLD_POSITION).eax(object).esi(vector)).await.eax;
    let blocked = h
        .call("barrel start location test 11c120", GuestCall::new(START_LOCATION_TEST).ecx(body.wrapping_add(0x28)).edi(position).args([0]))
        .await
        .eax as u8
        != 0;
    !blocked
}
