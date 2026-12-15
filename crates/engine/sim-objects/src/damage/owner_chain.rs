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

use crate::callout::Callout;

/// The object table's pointer.
pub const OBJECTS: u32 = 0x004e_0300;
pub const LOOKUP: u32 = 0x000b_adc0;

/// The guest function the kernel calls, for the lift's keep list.
pub const CALLS: &[u32] = &[LOOKUP];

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
        if (slot as i32) < h.read_u32(table.wrapping_add(0x38)) as i32 {
            let header = h.read_u32(table.wrapping_add(0x24)).wrapping_mul(slot).wrapping_add(h.read_u32(table.wrapping_add(0x44)));
            let salt = h.read_u16(header) as i16;
            if salt != 0
                && i32::from(salt) == (o as i32) >> 16
                && (1u32 << (h.read_u8(header.wrapping_add(3)) & 31)) & 3 != 0
                && h.read_u32(header.wrapping_add(8)) != 0
            {
                let found = h.call("damage owner chain lookup badc0", GuestCall::new(LOOKUP).eax(o).args([3])).await.eax;
                return if found != 0 { h.read_u32(found.wrapping_add(0x13c)) } else { u32::MAX };
            }
        }
        let header = h.read_u32(table.wrapping_add(0x44)).wrapping_add(slot.wrapping_mul(12));
        o = h.read_u32(h.read_u32(header.wrapping_add(8)).wrapping_add(0x14));
        if o == u32::MAX {
            return u32::MAX;
        }
    }
}
