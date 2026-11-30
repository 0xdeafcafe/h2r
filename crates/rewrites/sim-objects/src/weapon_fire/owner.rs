//! The weapon update's holder callees `102f70`, `106280`, `1061c0` and
//! `105fa0` as typed kernels (docs/rewrites/sim-bridge/lifted-to-rust-map.md, "Weapon
//! update callees"), read at their addresses with `h2 disasm`.
//!
//! | Function | In | Does |
//! |---|---|---|
//! | `102f70` stop | `eax` weapon, `ecx` barrel | for barrel 0 or 1 whose block byte `+1` is not 1, clears bit 6 of the block's byte `+4` |
//! | `106280` owner test | `eax` weapon; stack: word out, byte out; `ret 8` | when fewer ticks than the rate word have passed since the body's `+24c`, and the owner `+194` names a live object of any type, stores it and the body's byte `+177`; `al` |
//! | `1061c0` owner link | `eax` weapon; stack: handle out, byte out; `ret 8` | the body's link at `+1c8` (handle, index `+4`, charge `+1c`) when its charge reaches one and the definition `+38`'s record `+14` has bit 0; stores the handle and the index byte; `al` |
//! | `105fa0` feedback | `ebx` weapon; stack: code; `ret 4` | the local seat of the weapon (`166244`), its unit's weapon in the hand slot, then `ee680(code)` with `esi` set when that weapon is another |

use guest_layout::Datum;
use guest_layout::entry::GuestCall;

use super::NONE;
use crate::callout::Callout;
use crate::damage::guest::{GuestMem, ONE};

/// `[510c54]`: the clock record; its word `+2` is the tick rate, its dword `+8` the tick.
pub const CLOCK: u32 = 0x0051_0c54;
/// `(eax: handle; stack: type mask) -> eax; ret 4`, the typed object lookup (a second copy of `badc0`).
pub const OWNER_LOOKUP: u32 = 0x000b_ae20;
/// `(stack: object) -> eax; ret 4`, the local seat that has the object.
pub const NOTIFY_SEAT_OF: u32 = 0x0016_6244;
/// `(eax: code, edi: seat, esi: other; stack: object); ret 4`, the seat's feedback.
pub const NOTIFY_FEEDBACK: u32 = 0x000e_e680;
/// `[4e8c20]`: the seats' table, a dword per seat at `+0xc` naming its player.
pub const SEATS: u32 = 0x004e_8c20;
/// `[4e8c24]`: the players' array header; a player is `0x21c` bytes, its unit at `+0x2c`.
pub const PLAYERS: u32 = 0x004e_8c24;

fn sext16(v: u32) -> i32 {
    i32::from(v as u16 as i16)
}

/// `102f70`.
pub fn stop<H: GuestMem + ?Sized>(h: &mut H, weapon: u32, barrel: u32) {
    let barrel = sext16(barrel);
    if !(0..2).contains(&barrel) {
        return;
    }
    let block = h.body(Datum(weapon)).wrapping_add((barrel as u32).wrapping_mul(0x34)).wrapping_add(0x1a4);
    if h.read_u8(block.wrapping_add(1)) != 1 {
        let at = block.wrapping_add(4);
        h.write_u8(at, h.read_u8(at) & 0xbf);
    }
}

/// `106280`.
pub async fn owner_test<H: Callout>(h: &mut H, weapon: u32, word_at: u32, byte_at: u32) -> bool {
    let body = h.body(Datum(weapon));
    let clock = h.read_u32(CLOCK);
    let now = h.read_u32(clock.wrapping_add(8)) as i32;
    let rate = sext16(u32::from(h.read_u16(clock.wrapping_add(2))));
    let since = now.wrapping_sub(h.read_u32(body.wrapping_add(0x24c)) as i32);
    if since >= rate {
        return false;
    }
    let owner = h.read_u32(body.wrapping_add(0x194));
    if owner == NONE {
        return false;
    }
    if h.call("owner test lookup bae20", GuestCall::new(OWNER_LOOKUP).eax(owner).args([NONE])).await.eax == 0 {
        return false;
    }
    h.write_u32(word_at, owner);
    let byte = h.read_u8(body.wrapping_add(0x177));
    h.write_u8(byte_at, byte);
    true
}

/// `1061c0`.
pub async fn owner_link<H: Callout>(h: &mut H, weapon: u32, handle_at: u32, byte_at: u32) -> bool {
    let link = h.body(Datum(weapon)).wrapping_add(0x1c8);
    h.write_u32(handle_at, NONE);
    h.write_u8(byte_at, 0xff);
    let handle = h.read_u32(link);
    if handle == NONE {
        return false;
    }
    // `comiss; jb`: below one, or unordered, ends it.
    if !(h.f32_at(link.wrapping_add(0x1c)) >= h.f32_at(ONE)) {
        return false;
    }
    let object = h.call("owner link lookup bae20", GuestCall::new(OWNER_LOOKUP).eax(handle).args([NONE])).await.eax;
    if object == 0 {
        return false;
    }
    let index = h.read_u32(link.wrapping_add(4));
    if index == NONE {
        return false;
    }
    let tag = h.read_u32(object);
    let parent = h.read_u32(h.definition(tag).wrapping_add(0x38));
    if parent == NONE {
        return false;
    }
    let def = h.definition(parent);
    if (index as i32) < 0 || (index as i32) >= (h.read_u32(def.wrapping_add(0x68)) as i32) {
        return false;
    }
    let record = h.read_u32(def.wrapping_add(0x6c)).wrapping_add(index.wrapping_mul(0x1c));
    if h.read_u8(record.wrapping_add(0x14)) & 1 == 0 {
        return false;
    }
    h.write_u32(handle_at, handle);
    let byte = h.read_u8(link.wrapping_add(4));
    h.write_u8(byte_at, byte);
    true
}

/// `105fa0`: `eax` leaves as the feedback's.
pub async fn notify<H: Callout>(h: &mut H, weapon: u32, code: u32) -> u32 {
    let seat = h.call("notify seat 166244", GuestCall::new(NOTIFY_SEAT_OF).args([weapon])).await.eax;
    let mut unit = NONE;
    if seat != NONE {
        let player = h.read_u32(h.read_u32(SEATS).wrapping_add(seat.wrapping_mul(4)).wrapping_add(0xc));
        if player != NONE {
            let data = h.read_u32(h.read_u32(PLAYERS).wrapping_add(0x44));
            unit = h.read_u32(data.wrapping_add((player & 0xffff).wrapping_mul(0x21c)).wrapping_add(0x2c));
        }
    }
    let mut other = 0;
    if unit != NONE {
        let body = h.body(Datum(unit));
        let hand = i16::from(h.read_u8(body.wrapping_add(0x212)) as i8);
        let mut held = NONE;
        if hand != -1 {
            held = h.read_u32(body.wrapping_add((i32::from(hand) as u32).wrapping_mul(4)).wrapping_add(0x218));
        }
        other = u32::from(held != weapon);
    }
    h.call("notify feedback ee680", GuestCall::new(NOTIFY_FEEDBACK).eax(code).edi(seat).esi(other).args([weapon])).await.eax
}
