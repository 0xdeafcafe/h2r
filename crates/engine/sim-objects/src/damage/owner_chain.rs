//! `d7ae0`, the damage scale's owner chain, as a typed kernel
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Damage instance
//! callees"), transcribed from `h2 disasm`: `eax` the object, `eax` the
//! answer, no stack arguments. From the object up its parents (body
//! `+14`), the first live unit (a handle the object table's `+38` count,
//! `+24` element size and salt word take, type byte `+3` a biped's or a
//! vehicle's, body `+8` set) is looked up (`badc0(h, 3)`); the answer is
//! the lookup's `+13c`, or all ones when the lookup answers 0 or no
//! object up the chain is such a unit.

use guest_layout::entry::GuestCall;
use guest_layout::Off;

use crate::callout::Callout;
use crate::fields::{Fields, kind_part};
use crate::object_core::ObjectCore;
use crate::unit_part::UnitPart;

/// The guest function the kernel calls.
pub mod callee {
    /// `(eax: object; stack: type mask) -> eax`, the typed object lookup.
    pub const LOOKUP: u32 = 0x000b_adc0;
}

/// The guest globals the kernel reads.
pub mod global {
    /// The object table's pointer.
    pub const OBJECTS: u32 = 0x004e_0300;
}

use callee::*;
use global::*;

/// The guest function the kernel calls, for the lift's keep list.
pub const CALLS: &[u32] = &[LOOKUP];

/// The object table's header: the record size, the slots it holds, and the
/// records.
pub(super) const RECORD_SIZE: Off<u32> = Off::new(0x24);
const SLOT_COUNT: Off<i32> = Off::new(0x38);
pub(super) const RECORDS: Off<u32> = Off::new(0x44);

guest_layout::layout! {
    /// An object's table record.
    pub struct Header: 12 {
        /// The salt, zero for a free slot.
        SALT salt @ 0x00: i16,
        /// The object's type.
        KIND kind @ 0x03: u8,
        /// The object's body.
        BODY body @ 0x08: u32,
    }
}

/// The frame below the entry `ESP`: three pushes.
pub const FRAME: u32 = 0x0c;

/// `d7ae0 (eax: object) -> eax`, entered at `e`.
pub async fn owner_chain<H: Callout + Send>(h: &mut H, e: u32, object: u32) -> u32 {
    h.enter(e.wrapping_sub(FRAME));
    if object == u32::MAX {
        return u32::MAX;
    }
    let table = h.read_u32(OBJECTS);
    let mut o = object;
    loop {
        let slot = o & 0xffff;
        if (slot as i32) < h.field(table, SLOT_COUNT) {
            let header = h.field(table, RECORD_SIZE).wrapping_mul(slot).wrapping_add(h.field(table, RECORDS));
            let salt = h.field(header, Header::SALT);
            if salt != 0
                && i32::from(salt) == (o as i32) >> 16
                && (1u32 << (h.field(header, Header::KIND) & 31)) & 3 != 0
                && h.field(header, Header::BODY) != 0
            {
                let found = h.call("damage owner chain lookup badc0", GuestCall::new(LOOKUP).eax(o).args([3])).await.eax;
                return if found != 0 { h.field(kind_part(found), UnitPart::PLAYER).0 } else { u32::MAX };
            }
        }
        let header = h.field(table, RECORDS).wrapping_add(slot.wrapping_mul(Header::SIZE));
        o = h.field(h.field(header, Header::BODY), ObjectCore::PARENT).0;
        if o == u32::MAX {
            return u32::MAX;
        }
    }
}
