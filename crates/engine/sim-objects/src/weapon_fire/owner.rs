//! The weapon update's holder callees `102f70`, `106280`, `1061c0` and
//! `105fa0` as typed kernels (docs/engine/sim-bridge/lifted-to-rust-map.md, "Weapon
//! update callees"), read at their addresses with `h2 disasm`.
//!
//! | Function | In | Does |
//! |---|---|---|
//! | `102f70` stop | `eax` weapon, `ecx` barrel | for barrel 0 or 1 whose block byte `+1` is not 1, clears bit 6 of the block's byte `+4` |
//! | `106280` owner test | `eax` weapon; stack: word out, byte out; `ret 8` | when fewer ticks than the rate word have passed since the body's `+24c`, and the owner `+194` names a live object of any type, stores it and the body's byte `+177`; `al` |
//! | `1061c0` owner link | `eax` weapon; stack: handle out, byte out; `ret 8` | the body's link at `+1c8` (handle, index `+4`, charge `+1c`) when its charge reaches one and the definition `+38`'s record `+14` has bit 0; stores the handle and the index byte; `al` |
//! | `105fa0` feedback | `ebx` weapon; stack: code; `ret 4` | the local seat of the weapon (`166244`), its unit's weapon in the hand slot, then `ee680(code)` with `esi` set when that weapon is another |

use guest_layout::entry::GuestCall;
use guest_layout::{Datum, Off};
use sim_tags::generated::layout::{Hlmt, HlmtTargets, Obje};

use super::NONE;
use crate::callout::Callout;
use crate::damage::guest::{GuestMem, IMAGE_ONE};
use crate::fields::{Fields, kind_part};
use crate::object_core::ObjectCore;
use crate::unit_part::UnitPart;
use crate::weapon::part::{BarrelState, WeaponPart, WeaponTail, barrel_state, tail};

/// The guest functions the holder callees call.
pub mod callee {
    /// `(eax: handle; stack: type mask) -> eax; ret 4`, the typed object lookup (a second copy of `badc0`).
    pub const OWNER_LOOKUP: u32 = 0x000b_ae20;
    /// `(stack: object) -> eax; ret 4`, the local seat that has the object.
    pub const NOTIFY_SEAT_OF: u32 = 0x0016_6244;
    /// `(eax: code, edi: seat, esi: other; stack: object); ret 4`, the seat's feedback.
    pub const NOTIFY_FEEDBACK: u32 = 0x000e_e680;
}

/// The guest globals the holder callees read.
pub mod global {
    /// `[510c54]`: the clock record; its word `+2` is the tick rate, its dword `+8` the tick.
    pub const CLOCK: u32 = 0x0051_0c54;
    /// `[4e8c20]`: the seats' table, a dword per seat at `+0xc` naming its player.
    pub const SEATS: u32 = 0x004e_8c20;
    /// `[4e8c24]`: the players' array header; a player is `0x21c` bytes, its unit at `+0x2c`.
    pub const PLAYERS: u32 = 0x004e_8c24;
}

use callee::*;
use global::*;

/// The clock record's tick rate word and the tick.
const TICK_RATE: Off<i16> = Off::new(2);
const TICK: Off<i32> = Off::new(8);

/// The seats' table: a dword per seat from `+0xc`, naming its player.
const SEAT_PLAYERS: Off<[u32; 4]> = Off::new(0xc);

guest_layout::layout! {
    /// A player's record in [`PLAYERS`]' data.
    pub struct Player: 0x21c {
        /// The player's unit.
        UNIT unit @ 0x2c: u32,
    }
}

/// The players' data pointer's offset in the array header.
const DATA: Off<u32> = Off::new(0x44);
/// [`BarrelState::FLAGS`] bit 6, which [`stop`] clears.
const HELD_BACK: u8 = 1 << 6;
/// The barrel state that [`stop`] leaves alone.
const BARREL_FIRING: u8 = 1;
/// [`HlmtTargets::FLAGS`] bit 0: the target links an owner.
const LINKS_OWNER: u32 = 1;

fn sext16(v: u32) -> i32 {
    i32::from(v as u16 as i16)
}

/// `102f70`.
pub fn stop<H: GuestMem + ?Sized>(h: &mut H, weapon: u32, barrel: u32) {
    let barrel = sext16(barrel);
    if !(0..2).contains(&barrel) {
        return;
    }
    let block = barrel_state(h.body(Datum(weapon)), barrel as u32);
    if h.field(block, BarrelState::STATE) != BARREL_FIRING {
        let flags = h.field(block, BarrelState::FLAGS);
        h.set_field(block, BarrelState::FLAGS, flags & !HELD_BACK);
    }
}

/// `106280`.
pub async fn owner_test<H: Callout>(h: &mut H, weapon: u32, word_at: u32, byte_at: u32) -> bool {
    let body = h.body(Datum(weapon));
    let clock = h.read_u32(CLOCK);
    let now = h.field(clock, TICK);
    let rate = i32::from(h.field(clock, TICK_RATE));
    let since = now.wrapping_sub(h.field(tail(body), WeaponTail::OWNER_TIME) as i32);
    if since >= rate {
        return false;
    }
    let owner = h.field(kind_part(body), WeaponPart::TARGET);
    if owner == NONE {
        return false;
    }
    if h.call("owner test lookup bae20", GuestCall::new(OWNER_LOOKUP).eax(owner).args([NONE])).await.eax == 0 {
        return false;
    }
    h.write_u32(word_at, owner);
    let byte = h.field(kind_part(body), WeaponPart::TARGET_NODE);
    h.write_u8(byte_at, byte as u8);
    true
}

/// `1061c0`.
pub async fn owner_link<H: Callout>(h: &mut H, weapon: u32, handle_at: u32, byte_at: u32) -> bool {
    let part = kind_part(h.body(Datum(weapon)));
    h.write_u32(handle_at, NONE);
    h.write_u8(byte_at, 0xff);
    let handle = h.field(part, WeaponPart::LINK_HANDLE);
    if handle == NONE {
        return false;
    }
    // `comiss; jb`: below one, or unordered, ends it.
    if !(h.field(part, WeaponPart::LINK_CHARGE) >= h.f32_at(IMAGE_ONE)) {
        return false;
    }
    let object = h.call("owner link lookup bae20", GuestCall::new(OWNER_LOOKUP).eax(handle).args([NONE])).await.eax;
    if object == 0 {
        return false;
    }
    let index = h.field(part, WeaponPart::LINK_INDEX);
    if index == NONE {
        return false;
    }
    let tag = h.field(object, ObjectCore::DEFINITION).0;
    let model = h.field(h.definition(tag), Obje::MODEL).0;
    if model == NONE {
        return false;
    }
    let def = h.definition(model);
    if (index as i32) < 0 || (index as i32) >= h.field(def, Hlmt::TARGETS_COUNT) {
        return false;
    }
    let record = h.field(def, Hlmt::TARGETS).wrapping_add(index.wrapping_mul(HlmtTargets::SIZE));
    if h.field(record, HlmtTargets::FLAGS) & LINKS_OWNER == 0 {
        return false;
    }
    h.write_u32(handle_at, handle);
    let byte = h.field(part, WeaponPart::LINK_INDEX) as u8;
    h.write_u8(byte_at, byte);
    true
}

/// `105fa0`: `eax` leaves as the feedback's.
pub async fn notify<H: Callout>(h: &mut H, weapon: u32, code: u32) -> u32 {
    let seat = h.call("notify seat 166244", GuestCall::new(NOTIFY_SEAT_OF).args([weapon])).await.eax;
    let mut unit = NONE;
    if seat != NONE {
        let player = h.element(h.read_u32(SEATS), SEAT_PLAYERS, seat);
        if player != NONE {
            let data = h.field(h.read_u32(PLAYERS), DATA);
            unit = h.field(data.wrapping_add((player & 0xffff).wrapping_mul(Player::SIZE)), Player::UNIT);
        }
    }
    let mut other = 0;
    if unit != NONE {
        let part = kind_part(h.body(Datum(unit)));
        let hand = i16::from(h.field(part, UnitPart::WEAPON_INDEX));
        let mut held = NONE;
        if hand != -1 {
            held = h.element(part, UnitPart::WEAPONS, i32::from(hand) as u32).0;
        }
        other = u32::from(held != weapon);
    }
    h.call("notify feedback ee680", GuestCall::new(NOTIFY_FEEDBACK).eax(code).edi(seat).esi(other).args([weapon])).await.eax
}
