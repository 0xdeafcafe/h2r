//! A weapon's own part of the body as a typed record
//! (docs/rewrites/sim-world/sim-world-design.md, "Objects in particular", step 2, kind
//! part; slice K5): the `0x11c` bytes from `0x12c` to the body's end at
//! `0x248` ([`BODY_MIN`](super::BODY_MIN)), beside
//! [`ObjectCore`](crate::ObjectCore). The writers ([`writers`](super::writers))
//! name a field here, not an offset. The update's kernels keep their
//! absolute offsets over [`ObjectRecord`] ([`body`](super::body)).
//!
//! Offsets in the record count from [`PART`](crate::kind_part::PART): a
//! field at body `+0x1a8` is at `0x7c` here. The record is retail's layout
//! in bytes (`storage = bytes`); the bytes no field names are carried
//! unchanged and `sim-bridge/untyped-bytes.toml` bounds them. The barrel
//! states (`0x34` bytes apiece from body `+1a4`) and the magazine states
//! (`0x10` bytes apiece from body `+224`) are arrays of the definition's
//! records; the fields below are the first element's, and [`barrel`] and
//! [`magazine`] place the others.

use guest_layout::{Field, Off};

use crate::table::ObjectRecord;

/// A barrel's state: `0x34` bytes at body `+1a4 + 34 * index`.
pub const BARREL_SIZE: u32 = 0x34;
/// A magazine's state: `0x10` bytes at body `+224 + 10 * index`.
pub const MAGAZINE_SIZE: u32 = 0x10;

guest_layout::record! {
    /// A weapon body's own fields (`0x11c` bytes from body `+0x12c`).
    pub struct WeaponPart: 0x11c, storage = bytes {
        /// Body `+12c`: bit 0 the weapon is in a holder's hand, bit 3 the
        /// magazines report their rounds (`102b90` tells `100b80`).
        flags @ 0x00: u32,
        /// Body `+1a8`: the first barrel's flag bits. Bit 2 is set by
        /// `100390`, bit 5 by `1003e0`.
        barrel_flags @ 0x7c: u8,
        /// Body `+224`: the first magazine's state word (0 idle, 4 and 5
        /// are the reload states `102a80` and `102cc0` test).
        magazine_state @ 0xf8: i16,
        /// Body `+22c`: the first magazine's rounds.
        magazine_rounds @ 0x100: u16,
        /// Body `+230`, `+232`: set to none by `102b90`.
        magazine_hold @ 0x104: i16,
        magazine_hold_2 @ 0x106: i16,
        /// Body `+244`: the effect handle the update keeps.
        effect @ 0x118: u32,
    }
}

/// The offset in the part of byte `at` of barrel `index`'s state (`at` from
/// the state's start); `index` is the signed value retail multiplies, so a
/// negative one wraps.
pub const fn barrel(index: i32, at: u32) -> u32 {
    0x78u32.wrapping_add((index.wrapping_mul(BARREL_SIZE as i32)) as u32).wrapping_add(at)
}

/// The offset in the part of byte `at` of magazine `index`'s state.
pub const fn magazine(index: i32, at: u32) -> u32 {
    0xf8u32.wrapping_add((index.wrapping_mul(MAGAZINE_SIZE as i32)) as u32).wrapping_add(at)
}

impl ObjectRecord {
    /// A field of the weapon part at the part offset `at` (see [`barrel`],
    /// [`magazine`]). Panics when the body does not reach it.
    pub fn weapon_at<T: Field>(&self, at: u32) -> T {
        self.part_field(Off::<T>::new(at))
    }

    /// Sets a field of the weapon part at the part offset `at`.
    pub fn set_weapon_at<T: Field>(&mut self, at: u32, v: T) {
        self.set_part_field(Off::<T>::new(at), v)
    }
}
