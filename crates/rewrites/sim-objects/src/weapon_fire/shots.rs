//! The barrel projectile's step `fa100` and the shot record `15cca0` as
//! typed kernels (docs/engine/lifted-to-rust-map.md, "Weapon fire"), each
//! read at its address with `h2 disasm`.
//!
//! | Entry | In | Out |
//! |---|---|---|
//! | `fa100` | `ecx` projectile | `eax` the step's, or the body |
//! | `15cca0` | stack: object, byte; `ret 8` | `eax` the record's id in `ax`, or none |
//!
//! `fa100` runs the projectile step `f8eb0` (typed) on a projectile whose
//! definition `+bc` bit 5 is set, with a copy of the body's vector `+88` on
//! the entry's frame (12 bytes at `esp - 0xc`).
//!
//! `15cca0` keeps eight shot records per object (8 bytes each from record
//! `+1d8`: a word id, a byte, a dword time) in the object record array
//! `[[4e8c24] + 44] + slot * 21c`, for the netcode's table of the current
//! game mode (`[55e4d0 + mode * 4]`, none: no record). It takes the first
//! empty slot or the first older than a limit (`60` times the clock's word
//! `+2`), else the oldest, stamps it with the next id (the word counter
//! `[47ff84]`), the byte and the clock's dword `+8`, and tells the netcode
//! (`196ef0` maps the byte, `196e60` records it).

use guest_layout::Datum;
use guest_layout::entry::GuestCall;

use super::{NONE, addr, body};
use crate::callout::{Callout, bit};
use crate::damage::guest::GuestMem;

/// The globals `15cca0` reads.
pub mod globals {
    /// A pointer to the game globals; its `+c14` is the mode index.
    pub const MODE_GLOBALS: u32 = 0x004e_9ae8;
    /// The tables by mode index.
    pub const MODE_TABLE: u32 = 0x0055_e4d0;
    /// The clock record's pointer; word `+2` is a rate, dword `+8` the time.
    pub const CLOCK: u32 = 0x0051_0c54;
    /// The object record array's pointer; its `+44` is the records.
    pub const RECORDS: u32 = 0x004e_8c24;
    /// The shot id counter, a word read as a dword and incremented as a word.
    pub const COUNTER: u32 = 0x0047_ff84;
}

/// `fa100 (ecx: projectile)`. `frame` is the entry's `esp`; the vector copy
/// is the 12 bytes below it, and the step's frame lies below that.
pub async fn barrel_projectile<H: Callout + ?Sized>(h: &mut H, projectile: u32, frame: u32) -> u32 {
    let b = h.body(Datum(projectile));
    let def = h.definition(h.read_u32(b.wrapping_add(body::TAG)));
    if !bit(h.read_u32(def.wrapping_add(0xbc)), 5) {
        return b;
    }
    let vector = frame.wrapping_sub(0xc);
    for i in 0..3 {
        let v = h.read_u32(b.wrapping_add(0x88 + 4 * i));
        h.write_u32(vector.wrapping_add(4 * i), v);
    }
    h.call("barrel projectile step f8eb0", GuestCall::new(addr::PROJECTILE_STEP).args([projectile, vector])).await.eax
}

/// `15cca0 (stack: object, byte) -> eax`; `ret 8`.
pub async fn shot_record<H: Callout + ?Sized>(h: &mut H, object: u32, byte: u8) -> u32 {
    let mode = h.read_u32(h.read_u32(globals::MODE_GLOBALS).wrapping_add(0xc14));
    let table = h.read_u32(globals::MODE_TABLE.wrapping_add(mode.wrapping_mul(4)));
    if table == 0 || object == NONE {
        return NONE;
    }
    let clock = h.read_u32(globals::CLOCK);
    let limit = i32::from(h.read_u16(clock.wrapping_add(2)) as i16).wrapping_mul(0x3c);
    let now = h.read_u32(clock.wrapping_add(8));
    let slot = object & 0xffff;
    let records = h.read_u32(h.read_u32(globals::RECORDS).wrapping_add(0x44));
    let record = slot.wrapping_mul(0x21c).wrapping_add(records);
    let at = |i: u32| record.wrapping_add(0x1d8).wrapping_add(i * 8);

    let mut pick = 0u32;
    let mut oldest = 0i32;
    for i in 0..8 {
        let age = (now as i32).wrapping_sub(h.read_u32(at(i).wrapping_add(4)) as i32);
        if h.read_u16(at(i)) == 0xffff || age > limit {
            pick = i;
            break;
        }
        if age > oldest {
            pick = i;
            oldest = age;
        }
    }

    let id = h.read_u32(globals::COUNTER);
    let counter = h.read_u16(globals::COUNTER).wrapping_add(1);
    h.write_u16(globals::COUNTER, counter);
    h.write_u16(at(pick), id as u16);
    h.write_u8(at(pick).wrapping_add(2), byte);
    h.write_u32(at(pick).wrapping_add(4), now);
    // `ecx` is the limit with its low byte replaced by the byte.
    let ecx = ((limit as u32) & !0xff) | u32::from(byte);
    let code = h.call("shot record code 196ef0", GuestCall::new(addr::SHOT_CODE).ecx(ecx)).await.eax;
    let told = h.call("shot record tell 196e60", GuestCall::new(addr::SHOT_TELL).eax(4).ebx(1).ecx(slot).args([code])).await.eax;
    (told & 0xffff_0000) | (id & 0xffff)
}
