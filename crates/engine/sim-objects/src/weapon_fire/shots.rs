//! The barrel projectile's step `fa100` and the shot record `15cca0` as
//! typed kernels (docs/engine/sim-bridge/lifted-to-rust-map.md, "Weapon fire"), each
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

use guest_layout::entry::GuestCall;
use guest_layout::{Datum, Off};

use super::barrel::words;
use super::{NONE, callee};
use crate::callout::{Callout, bit};
use crate::fields::Fields;
use crate::object_core::ObjectCore;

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

use globals::*;

/// The game globals' mode index.
const MODE_INDEX: Off<u32> = Off::new(0xc14);
/// The clock's tick rate word and tick.
const TICK_RATE: Off<i16> = Off::new(2);
const TICK: Off<u32> = Off::new(8);
/// The object records' data pointer in the array's header.
const DATA: Off<u32> = Off::new(0x44);
/// The shot id counter's word.
const COUNTER_WORD: Off<u16> = Off::new(0);

guest_layout::layout! {
    /// An object's record in the array ([`globals::RECORDS`]'s data).
    pub struct ObjectRecord: 0x21c {
        /// The eight shot records the netcode stamps.
        SHOTS shots @ 0x1d8: [u8; 64],
    }
}

guest_layout::layout! {
    /// A shot record: eight bytes.
    pub struct ShotRecord: 8 {
        /// The shot's id, all ones for an empty slot.
        ID id @ 0x00: u16,
        /// The byte the shot was stamped with.
        CODE code @ 0x02: u8,
        /// The game time the shot was stamped at.
        TIME time @ 0x04: u32,
    }
}

/// The projectile definition's flag word (`+bc`), which no generated field
/// names.
const PROJECTILE_FLAGS: Off<u32> = Off::new(0xbc);
/// [`PROJECTILE_FLAGS`] bit 5: the barrel's step runs the projectile step.
const STEPS: u32 = 5;
/// The shot records an object keeps.
const SHOTS: u32 = 8;
/// The 12-byte copy of the velocity below the entry's `esp` that the
/// projectile step is handed, as raw words.
const VECTOR: Off<[u32; 3]> = Off::new(0);

/// `fa100 (ecx: projectile)`. `frame` is the entry's `esp`; the vector copy
/// is the 12 bytes below it, and the step's frame lies below that.
pub async fn barrel_projectile<H: Callout>(h: &mut H, projectile: u32, frame: u32) -> u32 {
    let b = h.body(Datum(projectile));
    let def = h.definition(h.field(b, ObjectCore::DEFINITION).0);
    if !bit(h.field(def, PROJECTILE_FLAGS), STEPS) {
        return b;
    }
    let vector = frame.wrapping_sub(0xc);
    for i in 0..3 {
        let v = h.element(b, words(ObjectCore::VELOCITY), i);
        h.set_element(vector, VECTOR, i, v);
    }
    h.call("barrel projectile step f8eb0", GuestCall::new(callee::PROJECTILE_STEP).args([projectile, vector])).await.eax
}

/// `15cca0 (stack: object, byte) -> eax`; `ret 8`.
pub async fn shot_record<H: Callout>(h: &mut H, object: u32, byte: u8) -> u32 {
    let mode = h.field(h.read_u32(MODE_GLOBALS), MODE_INDEX);
    let table = h.read_u32(MODE_TABLE.wrapping_add(mode.wrapping_mul(4)));
    if table == 0 || object == NONE {
        return NONE;
    }
    let clock = h.read_u32(CLOCK);
    let limit = i32::from(h.field(clock, TICK_RATE)).wrapping_mul(0x3c);
    let now = h.field(clock, TICK);
    let slot = object & 0xffff;
    let records = h.field(h.read_u32(RECORDS), DATA);
    let record = slot.wrapping_mul(ObjectRecord::SIZE).wrapping_add(records);
    let at = |i: u32| ObjectRecord::SHOTS.at(record).wrapping_add(i * ShotRecord::SIZE);

    let mut pick = 0u32;
    let mut oldest = 0i32;
    for i in 0..SHOTS {
        let age = (now as i32).wrapping_sub(h.field(at(i), ShotRecord::TIME) as i32);
        if h.field(at(i), ShotRecord::ID) == 0xffff || age > limit {
            pick = i;
            break;
        }
        if age > oldest {
            pick = i;
            oldest = age;
        }
    }

    let id = h.read_u32(COUNTER);
    let counter = h.field(COUNTER, COUNTER_WORD).wrapping_add(1);
    h.set_field(COUNTER, COUNTER_WORD, counter);
    h.set_field(at(pick), ShotRecord::ID, id as u16);
    h.set_field(at(pick), ShotRecord::CODE, byte);
    h.set_field(at(pick), ShotRecord::TIME, now);
    // `ecx` is the limit with its low byte replaced by the byte.
    let ecx = ((limit as u32) & !0xff) | u32::from(byte);
    let code = h.call("shot record code 196ef0", GuestCall::new(callee::SHOT_CODE).ecx(ecx)).await.eax;
    let told = h.call("shot record tell 196e60", GuestCall::new(callee::SHOT_TELL).eax(4).ebx(1).ecx(slot).args([code])).await.eax;
    (told & 0xffff_0000) | (id & 0xffff)
}
