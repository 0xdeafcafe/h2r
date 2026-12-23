//! Four small item functions, as kernels over a [`Callout`] host,
//! transcribed from `h2 disasm` (docs/engine/sim-bridge/lifted-to-rust-map.md,
//! "Biped leaves"): the drop reset `10c850`, the held test `10cf50`, the
//! first counted item `10ca00` and the flag refresh `10ccc0`. Their callees
//! are guest calls at retail's `ESP` and registers.

use guest_layout::entry::GuestCall;
use guest_layout::{Datum, DatumArray, ObjectHeader, ObjectType, points};

use super::ItemPart;
use crate::callout::Callout;
use crate::fields::{Fields, kind_part};
use crate::unit_part::UnitPart;

/// The image's guest callees, by address.
pub mod callee {
    /// `b9b90 (dl 0; object)`, `ret 4`.
    pub const WAKE_OBJECT: u32 = 0x000b_9b90;
    /// `baeb0 (iterator) -> eax body`, `ret 4`: the objects' iterator.
    pub const NEXT_OBJECT: u32 = guest_layout::points::OBJECT_ITERATOR_NEXT.base;
    /// `15e300`: the multiplayer item's notice.
    pub const ITEM_NOTICE: u32 = 0x0015_e300;
}

pub use callee::*;

guest_layout::layout! {
    /// The objects' iterator `baeb0` walks, at `E-10`.
    struct ObjectIterator: 0x10 {
        /// The object types it visits, a bit apiece ([`ObjectType`]).
        TYPES types @ 0x0: u32,
        /// A byte the walk starts set.
        STARTED started @ 0x4: u8,
        /// A word the walk starts cleared.
        SLOT slot @ 0x6: u16,
        /// The handle of the object it answered last, none to begin.
        HANDLE handle @ 0x8: u32,
    }
}

/// The types `10ca00` visits: weapons, equipment and garbage.
const ITEM_TYPES: u32 =
    1 << ObjectType::Weapon as u32 | 1 << ObjectType::Equipment as u32 | 1 << ObjectType::Garbage as u32;
/// The filler retail's frame holds under the iterator.
const FILLER: u32 = 0x8686_8686;
/// Where the iterator sits below the entry's `ESP`, the filler word under
/// it, the slot that keeps the last body, and the `ESP` of `baeb0`'s call.
const ITERATOR: u32 = 0x10;
const FILLER_SLOT: u32 = 4;
const BODY_SLOT: u32 = 0x14;
const ITERATOR_CALL: u32 = 0x18;
/// Flag bits of [`ItemPart::FLAG_BYTE`]: holder has a player, held, held by a second hand.
const HOLDER_HAS_PLAYER: u8 = 1 << 3;
const HELD: u8 = 1 << 0;
const HELD_SECOND: u8 = 1 << 1;
/// The objects' array: the pointer to its table of headers.
fn headers<H: Callout>(h: &H) -> u32 {
    h.field(h.read_u32(points::OBJECTS.base), DatumArray::DATA)
}

/// `10c850 (ecx item)`; `ret`. `e` is the entry `ESP`; `b9b90` takes `dl` 0
/// (`edx` the objects' data past it). Clears the bounce count (`+13a`) and
/// the resting bit of `+12c` after `b9b90`. Answers `b9b90`'s `eax`.
pub async fn drop_reset<H: Callout>(h: &mut H, e: u32, item: u32) -> u32 {
    let body = h.body(Datum(item));
    let data = headers(h);
    h.enter(e.wrapping_sub(4));
    let g = GuestCall::new(callee::WAKE_OBJECT)
        .eax((item & 0xffff).wrapping_mul(3))
        .ecx(item)
        .edx(data & !0xff)
        .esi(body)
        .args([item]);
    let eax = h.call("item drop reset b9b90", g).await.eax;
    let part = kind_part(body);
    h.set_field(part, ItemPart::BOUNCES, 0);
    let b = h.field(part, ItemPart::FLAG_BYTE);
    h.set_field(part, ItemPart::FLAG_BYTE, b & !ItemPart::RESTING_ON_SURFACE);
    eax
}

/// `10cf50 (ecx item) -> al`; `ret`: bit 0 of `+12c` set and bit 1
/// clear. `eax` is the entry's past `al`.
pub fn held<H: Callout>(h: &H, item: u32, eax: u32) -> u32 {
    let b = h.field(kind_part(h.body(Datum(item))), ItemPart::FLAG_BYTE);
    (eax & !0xff) | u32::from(b & HELD != 0 && b & HELD_SECOND == 0)
}

/// `10ca00 (out: stack 0) -> al`; `ret 4`. `e` is the entry `ESP`. Walks
/// the objects of mask `1c` (`baeb0` over the iterator at `E-10`) for the
/// first whose timer (`+12e`) is above 0, its handle into `[out]`, and
/// answers 1; 0 when there is none.
pub async fn first_counted<H: Callout>(h: &mut H, e: u32, out: u32) -> u32 {
    let it = e.wrapping_sub(ITERATOR);
    h.write_u32(e.wrapping_sub(FILLER_SLOT), FILLER);
    h.set_field(it, ObjectIterator::TYPES, ITEM_TYPES);
    h.set_field(it, ObjectIterator::STARTED, 1);
    h.set_field(it, ObjectIterator::SLOT, 0);
    h.set_field(it, ObjectIterator::HANDLE, u32::MAX);
    h.enter(e.wrapping_sub(ITERATOR_CALL));
    let mut first = true;
    loop {
        let g = if first {
            GuestCall::new(callee::NEXT_OBJECT).eax(it)
        } else {
            GuestCall::new(callee::NEXT_OBJECT).ecx(it)
        };
        first = false;
        let body = h.call("item first counted baeb0", g.ebx(0).args([it])).await.eax;
        h.write_u32(e.wrapping_sub(BODY_SLOT), body);
        if body == 0 {
            return 0;
        }
        if h.field(kind_part(body), ItemPart::TIMER) as i16 > 0 {
            let handle = h.field(it, ObjectIterator::HANDLE);
            h.write_u32(out, handle);
            return (out & !0xff) | 1;
        }
    }
}

/// `10ccc0 (eax item)`; `ret`. `e` is the entry `ESP`. Bit 3 of `+12c`
/// follows bit 0 with the object at `+154` holding a player (`+13c`); a
/// weapon with bit 6 of `+16c` then goes to `15e300`. Answers `eax` as
/// retail leaves it, which no caller reads.
pub async fn refresh<H: Callout>(h: &mut H, e: u32, item: u32, ecx: u32) -> u32 {
    let objects = h.read_u32(points::OBJECTS.base);
    let data = h.field(objects, DatumArray::DATA);
    let idx = (item & 0xffff).wrapping_mul(ObjectHeader::SIZE);
    let body = h.field(data.wrapping_add(idx), ObjectHeader::BODY);
    let part = kind_part(body);
    let flags = h.field(part, ItemPart::FLAG_BYTE);
    let mut ecx = ecx & !0xff;
    if flags & HELD != 0 {
        let other = h.field(part, ItemPart::HOLDER) & 0xffff;
        let obody = h.field(data.wrapping_add(other.wrapping_mul(ObjectHeader::SIZE)), ObjectHeader::BODY);
        let player = h.field(kind_part(obody), UnitPart::PLAYER).raw();
        ecx = (obody & !0xff) | u32::from(player != u32::MAX);
    }
    let flags = if ecx as u8 != 0 { flags | HOLDER_HAS_PLAYER } else { flags & !HOLDER_HAS_PLAYER };
    h.set_field(part, ItemPart::FLAG_BYTE, flags);
    let kind = h.field(h.field(objects, DatumArray::DATA).wrapping_add(idx), ObjectHeader::KIND);
    let kind_bit = 1u32.wrapping_shl(u32::from(kind));
    if kind_bit & 1 << ObjectType::Weapon as u32 == 0 {
        return idx;
    }
    let announces = h.field(part, ItemPart::NOTICE_FLAGS) >> 6;
    if announces & 1 == 0 {
        return idx;
    }
    let data2 = h.field(objects, DatumArray::DATA);
    h.enter(e.wrapping_sub(0xc));
    let g = GuestCall::new(callee::ITEM_NOTICE)
        .eax(idx)
        .ecx((data2 & !0xff) | u32::from(kind))
        .edx((body & !0xff) | u32::from(announces))
        .ebx(kind_bit)
        .esi(item)
        .edi(data);
    h.call("item refresh 15e300", g).await.eax
}
